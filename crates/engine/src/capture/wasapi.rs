//! Capture through WASAPI. Use each object only on the thread that created it.

use std::{
    collections::HashSet,
    ffi::c_void,
    marker::PhantomData,
    ptr,
    sync::mpsc::{self, Receiver, Sender},
    time::Instant,
};

use windows::{
    Win32::{
        Devices::FunctionDiscovery::PKEY_Device_FriendlyName,
        Foundation::*,
        Media::{
            Audio::*,
            KernelStreaming::{KSDATAFORMAT_SUBTYPE_PCM, WAVE_FORMAT_EXTENSIBLE},
            Multimedia::{KSDATAFORMAT_SUBTYPE_IEEE_FLOAT, WAVE_FORMAT_IEEE_FLOAT},
        },
        System::Com::{StructuredStorage::PropVariantToStringAlloc, *},
    },
    core::{HRESULT, HSTRING, Interface, PCWSTR, PWSTR, implement},
};

use super::{
    BUFFER, Category, Change, ClockReading, Device, DeviceId, DeviceState, Direction, Failure,
    Format, Packet, Role, StreamProperties, StreamSettings,
};

/// The PC's audio devices.
pub struct Devices {
    enumerator: IMMDeviceEnumerator,
    listener: IMMNotificationClient,
    changes: Receiver<(Instant, Change)>,
    // Last, so that it outlives the objects above: fields drop in declaration order.
    _com: Com,
}

impl Devices {
    /// Also starts listening for changes.
    pub fn new() -> Result<Self, Failure> {
        let com = Com::start()?;
        let (sender, changes) = mpsc::channel();
        let listener = IMMNotificationClient::from(Listener { sender });
        // SAFETY: COM is running on this thread, held by `com`. Windows keeps its own reference
        // to `listener` until it is unregistered in `Drop`.
        let enumerator = unsafe {
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            enumerator.RegisterEndpointNotificationCallback(&listener)?;
            enumerator
        };
        Ok(Self {
            enumerator,
            listener,
            changes,
            _com: com,
        })
    }

    /// The devices that are connected, or whose socket is.
    pub fn list(&self) -> Result<Vec<Device>, Failure> {
        let states = DEVICE_STATE(
            DEVICE_STATE_ACTIVE.0 | DEVICE_STATE_DISABLED.0 | DEVICE_STATE_UNPLUGGED.0,
        );
        let mut devices = Vec::new();
        for direction in [Direction::Input, Direction::Output] {
            // SAFETY: the objects are live, and the index is below the count.
            unsafe {
                let found = self
                    .enumerator
                    .EnumAudioEndpoints(flow(direction), states)?;
                for index in 0..found.GetCount()? {
                    let device = found.Item(index)?;
                    devices.push(Device {
                        id: id_of(&device)?,
                        name: name_of(&device).unwrap_or_else(|_| "unnamed".into()),
                        direction,
                        state: state(device.GetState()?),
                    });
                }
            }
        }
        Ok(devices)
    }

    /// `None` when there is no such device.
    pub fn default_device(
        &self,
        direction: Direction,
        role: Role,
    ) -> Result<Option<DeviceId>, Failure> {
        match self.default_endpoint(direction, role) {
            Ok(device) => Ok(Some(id_of(&device)?)),
            Err(error) if error.code() == ERROR_NOT_FOUND.to_hresult() => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    /// Starts capturing `device`, which is the default for `role`.
    pub fn open(
        &self,
        direction: Direction,
        role: Role,
        device: &DeviceId,
        settings: &StreamSettings,
    ) -> Result<Capture, Failure> {
        let endpoint = if settings.by_id {
            // SAFETY: the enumerator and the string are live.
            unsafe { self.enumerator.GetDevice(&HSTRING::from(&device.0))? }
        } else {
            let endpoint = self.default_endpoint(direction, role)?;
            if id_of(&endpoint)? != *device {
                return Err(failure(E_ABORT, "the default device has just changed"));
            }
            endpoint
        };
        Capture::start(endpoint, direction, settings.properties)
    }

    /// What Windows announced since the last call, and when.
    pub fn changes(&self) -> Vec<(Instant, Change)> {
        self.changes.try_iter().collect()
    }

    fn default_endpoint(
        &self,
        direction: Direction,
        role: Role,
    ) -> windows::core::Result<IMMDevice> {
        // SAFETY: the enumerator is live and the arguments are plain values.
        unsafe {
            self.enumerator
                .GetDefaultAudioEndpoint(flow(direction), erole(role))
        }
    }
}

impl Drop for Devices {
    fn drop(&mut self) {
        // SAFETY: both objects are live, and the listener was registered in `new`.
        unsafe {
            let _ = self
                .enumerator
                .UnregisterEndpointNotificationCallback(&self.listener);
        }
    }
}

/// One device being captured, until it is dropped.
pub struct Capture {
    device: IMMDevice,
    client: IAudioClient,
    packets: IAudioCaptureClient,
    clock: Result<IAudioClock, Failure>,
    format: Format,
    layout: Layout,
    // Last, so that it outlives the objects above: fields drop in declaration order.
    _com: Com,
}

impl Capture {
    fn start(
        device: IMMDevice,
        direction: Direction,
        properties: Option<StreamProperties>,
    ) -> Result<Self, Failure> {
        let com = Com::start()?;
        // SAFETY: COM is running on this thread, held by `com`. The calls come in the order
        // that WASAPI requires, and `properties` and `mix` outlive the calls they are given to.
        unsafe {
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            if let Some(properties) = properties {
                let properties = client_properties(properties);
                client
                    .cast::<IAudioClient2>()?
                    .SetClientProperties(&properties)?;
            }
            let mix = TaskMemory(client.GetMixFormat()?);
            let (mut format, layout) = read_format(&mix)?;
            let flags = match direction {
                Direction::Input => 0,
                Direction::Output => AUDCLNT_STREAMFLAGS_LOOPBACK,
            };
            let buffer = i64::try_from(BUFFER.as_nanos() / 100).expect("a few seconds");
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, buffer, 0, mix.0, None)?;
            format.buffer_frames = client.GetBufferSize()?;
            let packets = client.GetService()?;
            let clock = client.GetService().map_err(Failure::from);
            client.Start()?;
            Ok(Self {
                device,
                client,
                packets,
                clock,
                format,
                layout,
                _com: com,
            })
        }
    }

    pub fn format(&self) -> Format {
        self.format
    }

    /// `None` when nothing is waiting. After a failure, the stream is dead.
    pub fn read(&mut self) -> Result<Option<Packet>, Failure> {
        let mut data = ptr::null_mut();
        let mut frames = 0;
        let mut flags = 0;
        let mut position = 0;
        let mut pc_time = 0;
        // SAFETY: the pointers are to live locals. Between `GetBuffer` and `ReleaseBuffer`,
        // `data` points to `frames` frames in the format given to `Initialize`.
        let (samples, flags) = unsafe {
            if self.packets.GetNextPacketSize()? == 0 {
                return Ok(None);
            }
            self.packets.GetBuffer(
                &mut data,
                &mut frames,
                &mut flags,
                Some(&mut position),
                Some(&mut pc_time),
            )?;
            if frames == 0 {
                return Ok(None);
            }
            let flags = _AUDCLNT_BUFFERFLAGS(flags.cast_signed());
            let samples = if has(flags, AUDCLNT_BUFFERFLAGS_SILENT) {
                vec![0.0; frames as usize]
            } else {
                let bytes = frames as usize * self.layout.frame_bytes();
                self.layout.mono(std::slice::from_raw_parts(data, bytes))
            };
            self.packets.ReleaseBuffer(frames)?;
            (samples, flags)
        };
        let timed = !has(flags, AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR);
        Ok(Some(Packet {
            samples,
            silent: has(flags, AUDCLNT_BUFFERFLAGS_SILENT),
            discontinuity: has(flags, AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY),
            reading: timed.then_some(ClockReading {
                position,
                frequency: self.format.rate.into(),
                pc_time,
            }),
        }))
    }

    pub fn clock(&mut self) -> Result<ClockReading, Failure> {
        let clock = self.clock.as_ref().map_err(Clone::clone)?;
        let mut position = 0;
        let mut pc_time = 0;
        // SAFETY: the clock is live, and the pointers are to live locals.
        let frequency = unsafe {
            clock.GetPosition(&mut position, Some(&mut pc_time))?;
            clock.GetFrequency()?
        };
        Ok(ClockReading {
            position,
            frequency,
            pc_time,
        })
    }

    /// How many other processes have a stream running on this device.
    pub fn apps_playing(&mut self) -> Result<usize, Failure> {
        let mut playing = HashSet::new();
        // SAFETY: the objects are live, and the index is below the count.
        unsafe {
            // A manager that is kept may not know the sessions that began after it.
            let manager: IAudioSessionManager2 = self.device.Activate(CLSCTX_ALL, None)?;
            let sessions = manager.GetSessionEnumerator()?;
            for index in 0..sessions.GetCount()? {
                let session = sessions.GetSession(index)?;
                let process = session.cast::<IAudioSessionControl2>()?.GetProcessId()?;
                if session.GetState()? == AudioSessionStateActive && process != std::process::id() {
                    playing.insert(process);
                }
            }
        }
        Ok(playing.len())
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        // SAFETY: the client is live.
        unsafe {
            let _ = self.client.Stop();
        }
    }
}

/// Passes on what Windows announces. Windows calls it on its own threads, and must not wait.
#[implement(IMMNotificationClient)]
struct Listener {
    sender: Sender<(Instant, Change)>,
}

impl Listener {
    fn send(&self, change: Change) {
        // This fails only if `Devices` is gone, and then nobody needs the change.
        let _ = self.sender.send((Instant::now(), change));
    }
}

impl IMMNotificationClient_Impl for Listener_Impl {
    fn OnDeviceStateChanged(
        &self,
        device: &PCWSTR,
        new_state: DEVICE_STATE,
    ) -> windows::core::Result<()> {
        if let Some(device) = announced(device) {
            self.send(Change::State {
                device,
                state: state(new_state),
            });
        }
        Ok(())
    }

    fn OnDeviceAdded(&self, device: &PCWSTR) -> windows::core::Result<()> {
        if let Some(device) = announced(device) {
            self.send(Change::Added(device));
        }
        Ok(())
    }

    fn OnDeviceRemoved(&self, device: &PCWSTR) -> windows::core::Result<()> {
        if let Some(device) = announced(device) {
            self.send(Change::Removed(device));
        }
        Ok(())
    }

    fn OnDefaultDeviceChanged(
        &self,
        flow: EDataFlow,
        role: ERole,
        device: &PCWSTR,
    ) -> windows::core::Result<()> {
        let direction = if flow == eCapture {
            Direction::Input
        } else {
            Direction::Output
        };
        let role = if role == eConsole {
            Role::Default
        } else if role == eCommunications {
            Role::Communications
        } else {
            // The multimedia role, which nothing here uses.
            return Ok(());
        };
        self.send(Change::Default {
            direction,
            role,
            device: announced(device),
        });
        Ok(())
    }

    fn OnPropertyValueChanged(
        &self,
        _device: &PCWSTR,
        _key: &PROPERTYKEY,
    ) -> windows::core::Result<()> {
        Ok(())
    }
}

/// The device named in an announcement. `None` when Windows names none.
fn announced(device: &PCWSTR) -> Option<DeviceId> {
    if device.is_null() {
        return None;
    }
    // SAFETY: Windows passes a string that lives as long as the announcement.
    unsafe { device.to_string().ok().map(DeviceId) }
}

/// Keeps COM running on this thread.
struct Com(PhantomData<*const ()>);

impl Com {
    fn start() -> Result<Self, Failure> {
        // SAFETY: a plain call, paired with the one in `Drop` on this same thread, because a
        // `Com` is not `Send`.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
        Ok(Self(PhantomData))
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: a `Com` exists only after `CoInitializeEx` succeeded on this thread.
        unsafe { CoUninitialize() };
    }
}

/// Memory that Windows allocated for the caller to free.
struct TaskMemory<T>(*mut T);

impl<T> Drop for TaskMemory<T> {
    fn drop(&mut self) {
        // SAFETY: Windows allocated it with the matching allocator, and nothing else frees it.
        unsafe { CoTaskMemFree(Some(self.0.cast::<c_void>())) };
    }
}

#[derive(Clone, Copy)]
enum SampleType {
    F32,
    I16,
    I32,
}

/// How a device lays sound out in memory.
struct Layout {
    channels: usize,
    sample: SampleType,
}

impl Layout {
    fn sample_bytes(&self) -> usize {
        match self.sample {
            SampleType::I16 => 2,
            SampleType::F32 | SampleType::I32 => 4,
        }
    }

    fn frame_bytes(&self) -> usize {
        self.channels * self.sample_bytes()
    }

    /// Averages the channels of each frame.
    fn mono(&self, bytes: &[u8]) -> Vec<f32> {
        let sample = |b: &[u8]| match self.sample {
            SampleType::F32 => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            SampleType::I16 => f32::from(i16::from_le_bytes([b[0], b[1]])) / 32_768.0,
            SampleType::I32 => {
                i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / 2_147_483_648.0
            }
        };
        bytes
            .chunks_exact(self.frame_bytes())
            .map(|frame| {
                let sum: f32 = frame.chunks_exact(self.sample_bytes()).map(sample).sum();
                sum / self.channels as f32
            })
            .collect()
    }
}

/// Reads a format that Windows returned. `buffer_frames` is left at zero.
fn read_format(mix: &TaskMemory<WAVEFORMATEX>) -> Result<(Format, Layout), Failure> {
    // SAFETY: Windows returned a valid format, whose tag says whether it is the longer
    // structure. Both may be unaligned.
    let (format, extended) = unsafe {
        let format = mix.0.read_unaligned();
        let is_long = u32::from(format.wFormatTag) == WAVE_FORMAT_EXTENSIBLE;
        let extended = is_long.then(|| {
            mix.0
                .cast::<WAVEFORMATEXTENSIBLE>()
                .read_unaligned()
                .SubFormat
        });
        (format, extended)
    };
    let tag = u32::from(format.wFormatTag);
    let (is_float, is_pcm) = match extended {
        Some(kind) => (
            kind == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
            kind == KSDATAFORMAT_SUBTYPE_PCM,
        ),
        None => (tag == WAVE_FORMAT_IEEE_FLOAT, tag == WAVE_FORMAT_PCM),
    };
    let bits = format.wBitsPerSample;
    let sample = match (is_float, is_pcm, bits) {
        (true, _, 32) => SampleType::F32,
        (_, true, 16) => SampleType::I16,
        (_, true, 32) => SampleType::I32,
        _ => {
            return Err(failure(
                AUDCLNT_E_UNSUPPORTED_FORMAT,
                "the device uses a format that this program cannot read",
            ));
        }
    };
    let channels = format.nChannels;
    let layout = Layout {
        channels: channels.into(),
        sample,
    };
    if layout.frame_bytes() == 0 || layout.frame_bytes() != usize::from(format.nBlockAlign) {
        return Err(failure(
            AUDCLNT_E_UNSUPPORTED_FORMAT,
            "the device pads its samples in a way that this program cannot read",
        ));
    }
    let format = Format {
        rate: format.nSamplesPerSec,
        channels,
        bits,
        float: is_float,
        buffer_frames: 0,
    };
    Ok((format, layout))
}

fn client_properties(properties: StreamProperties) -> AudioClientProperties {
    AudioClientProperties {
        cbSize: u32::try_from(size_of::<AudioClientProperties>()).expect("a small structure"),
        bIsOffload: false.into(),
        eCategory: match properties.category {
            Category::Other => AudioCategory_Other,
            Category::Communications => AudioCategory_Communications,
            Category::Media => AudioCategory_Media,
            Category::Speech => AudioCategory_Speech,
        },
        Options: if properties.raw {
            AUDCLNT_STREAMOPTIONS_RAW
        } else {
            AUDCLNT_STREAMOPTIONS_NONE
        },
    }
}

fn id_of(device: &IMMDevice) -> Result<DeviceId, Failure> {
    // SAFETY: the device is live.
    let id = unsafe { device.GetId()? };
    Ok(DeviceId(take_string(id)?))
}

fn name_of(device: &IMMDevice) -> Result<String, Failure> {
    // SAFETY: the device is live, and `value` outlives the call that reads it.
    let name = unsafe {
        let value = device
            .OpenPropertyStore(STGM_READ)?
            .GetValue(&PKEY_Device_FriendlyName)?;
        PropVariantToStringAlloc(&value)?
    };
    take_string(name)
}

/// Copies a string that Windows allocated, and frees it.
fn take_string(string: PWSTR) -> Result<String, Failure> {
    let memory = TaskMemory(string.0);
    // SAFETY: Windows returned a string that ends with a zero, not freed before `memory` drops.
    let copy = unsafe { PWSTR(memory.0).to_string() };
    copy.map_err(|_| failure(E_UNEXPECTED, "Windows returned text that is not Unicode"))
}

fn flow(direction: Direction) -> EDataFlow {
    match direction {
        Direction::Input => eCapture,
        Direction::Output => eRender,
    }
}

fn erole(role: Role) -> ERole {
    match role {
        Role::Default => eConsole,
        Role::Communications => eCommunications,
    }
}

fn state(state: DEVICE_STATE) -> DeviceState {
    match state {
        DEVICE_STATE_ACTIVE => DeviceState::Active,
        DEVICE_STATE_DISABLED => DeviceState::Disabled,
        DEVICE_STATE_UNPLUGGED => DeviceState::Unplugged,
        _ => DeviceState::NotPresent,
    }
}

fn has(flags: _AUDCLNT_BUFFERFLAGS, flag: _AUDCLNT_BUFFERFLAGS) -> bool {
    flags.0 & flag.0 != 0
}

fn failure(code: HRESULT, message: &str) -> Failure {
    Failure {
        code: code.0,
        message: message.into(),
    }
}

impl From<windows::core::Error> for Failure {
    /// Uses the code only. Any text that came with the error could name a file or an app.
    fn from(error: windows::core::Error) -> Self {
        let code = error.code();
        // Windows has no text for the codes of its audio services.
        let message = match code {
            AUDCLNT_E_DEVICE_INVALIDATED => "the device was removed or its settings changed",
            AUDCLNT_E_RESOURCES_INVALIDATED => "the stream's resources were lost",
            AUDCLNT_E_SERVICE_NOT_RUNNING => "the Windows audio service is not running",
            AUDCLNT_E_DEVICE_IN_USE => "another program has exclusive use of the device",
            AUDCLNT_E_UNSUPPORTED_FORMAT => "the device refuses the format",
            AUDCLNT_E_RAW_MODE_UNSUPPORTED => "the device has no raw processing",
            AUDCLNT_E_ENDPOINT_CREATE_FAILED => "the device could not be opened",
            AUDCLNT_E_WRONG_ENDPOINT_TYPE => "the device is of the wrong type",
            AUDCLNT_E_BUFFER_ERROR => "no buffer was returned",
            _ => return failure(code, &code.message()),
        };
        failure(code, message)
    }
}
