# Architecture

A Cargo workspace with four crates:

| Crate | What it is |
| --- | --- |
| [`engine`](../crates/engine) | A library. Everything that calls Windows is here, and it knows nothing about any user interface. |
| [`encode-tone`](../crates/encode-tone) | An exe that uses the engine to encode a generated tone. |
| [`capture-test`](../crates/capture-test) | A throwaway exe that records to separate files and reports how Windows behaves. See its [usage guide](capture-test.md). |
| [`crash-test`](../crates/crash-test) | A throwaway exe that kills writers of a generated recording and measures what each method lets recover. See its [usage guide](crash-test.md). |

## Engine

It has two parts, which do not know each other: encoding and capture.

### Encoding

The interface is `Encoder`: create it with a path, write mono 16-bit samples at 48 kHz in chunks of any size, then finish. It writes AAC-LC at 96 kbps in an `.m4a` container, whatever the file name's extension. `create_as` chooses another container instead: a fragmented `.m4a`, or an ADTS stream. While the file is written, another handle can open it for writing, for example to flush it to disk.

The implementation uses the Media Foundation sink writer and the AAC encoder that comes with Windows. An ordinary `.m4a` is not playable until `finish` returns, so a crash before then loses it.

`FrameEncoder` uses the same AAC encoder directly, with no container: it takes the same samples, and returns AAC frames as they are ready, with the AudioSpecificConfig that describes them. Storing them is up to the caller.

An `Encoder` or a `FrameEncoder` belongs to the thread that created it.

`decoded_samples` decodes a file with the Media Foundation source reader, as Windows players do, and counts the samples.

### Capture

`capture` describes devices, streams and sound, and compiles on any system. `capture::wasapi` gets them from Windows:

- `Devices` lists the devices, says which are the defaults, opens them, and passes on what Windows announces about them.
- `Capture` is one open device. It is captured in shared mode, in the device's own format, and read by polling. An output is captured by loopback. Each packet has its channels averaged into one.

Nothing here chooses devices, follows changes or fills gaps: that is up to the caller. `Devices` and `Capture` belong to the thread that created them.

## capture-test

`run` holds all the logic: which devices to record, following changes, and the report. It reaches the PC through the `Audio` and `Stream` traits. `pc.rs` implements them with `capture::wasapi` and the real time, and adds nothing else.

Everything happens on one thread, so opening a slow device delays reading the others. Windows keeps two seconds of sound for each, and the report has a line for each long delay.

## crash-test

The library holds the logic, which runs on any system: the generated sound, how each method's file is recovered and written as an `.m4a`, what a power cut can leave of a file, how the sound is found in a decoded file, the progress that a writer reports, the command line and the report. The exe adds `trials.rs`, which starts a writing copy of the tool for each method and moment, kills it, and recovers what it left, and `writer.rs`, which writes with the engine on Windows. On Windows, `trials.rs` also has the engine decode each recovered file. A copy reports its progress on its output, one line at a time, so that what it said before it was killed is still there.

## Tests

The engine's tests call its public interface only, and run only on Windows. The encode test uses the real Windows encoder, then reads the file back with [Symphonia](https://github.com/pdeljanov/Symphonia), a decoder unrelated to Windows, so the test does not depend on Windows reading its own files correctly. Symphonia is a test dependency and is not in the exe.

The engine's encode tests also encode the tone into a fragmented `.m4a` and an ADTS stream, and through `FrameEncoder`, whose frames the test puts into ADTS to decode them. Others check that `decoded_samples` counts the samples of an encoded file, and refuses a file that is not sound.

`capture-test`'s tests call `run` with simulated devices and time, and check the report and the recordings; others read command lines. `crash-test`'s tests recover files built as each format's standard describes, cut short and zeroed at every point, read the `.m4a` it writes with Symphonia, and recover and decode two seconds of the sound that FFmpeg encoded. Both run on any system, and [mutation tests](maintenance.md#mutation-tests) check them. No test starts or kills writers: CI runs `crash-test` on Windows instead. No test covers `capture::wasapi` itself. CI runs `capture-test` on a [virtual audio device](maintenance.md#audio-devices-on-the-runners), which shows that streams open and deliver packets, and the rest needs a person at a PC with audio devices.
