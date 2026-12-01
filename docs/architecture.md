# Architecture

A Cargo workspace with three crates:

| Crate | What it is |
| --- | --- |
| [`engine`](../crates/engine) | A library. Everything that calls Windows is here, and it knows nothing about any user interface. |
| [`encode-tone`](../crates/encode-tone) | An exe that uses the engine to encode a generated tone. |
| [`capture-test`](../crates/capture-test) | A throwaway exe that records to separate files and reports how Windows behaves. See its [usage guide](capture-test.md). |

## Engine

It has two parts, which do not know each other: encoding and capture.

### Encoding

The interface is `Encoder`: create it with a path, write mono 16-bit samples at 48 kHz in chunks of any size, then finish. It writes AAC-LC at 96 kbps in an `.m4a` container, whatever the file name's extension.

The implementation uses the Media Foundation sink writer and the AAC encoder that comes with Windows. The file is not playable until `finish` returns, so a crash before then loses it.

An `Encoder` belongs to the thread that created it.

### Capture

`capture` describes devices, streams and sound, and compiles on any system. `capture::wasapi` gets them from Windows:

- `Devices` lists the devices, says which are the defaults, opens them, and passes on what Windows announces about them.
- `Capture` is one open device. It is captured in shared mode, in the device's own format, and read by polling. An output is captured by loopback. Each packet has its channels averaged into one.

Nothing here chooses devices, follows changes or fills gaps: that is up to the caller. `Devices` and `Capture` belong to the thread that created them.

## capture-test

`run` holds all the logic: which devices to record, following changes, and the report. It reaches the PC through the `Audio` and `Stream` traits. `pc.rs` implements them with `capture::wasapi` and the real time, and adds nothing else.

Everything happens on one thread, so opening a slow device delays reading the others. Windows keeps two seconds of sound for each, and the report has a line for each long delay.

## Tests

The engine's tests call its public interface only, and run only on Windows. The encode test uses the real Windows encoder, then reads the file back with [Symphonia](https://github.com/pdeljanov/Symphonia), a decoder unrelated to Windows, so the test does not depend on Windows reading its own files correctly. Symphonia is a test dependency and is not in the exe.

`capture-test`'s tests call `run` with simulated devices and time, and check the report and the recordings; others read command lines. They run on any system, and [mutation tests](maintenance.md#mutation-tests) check them. No test covers `capture::wasapi` itself. CI runs `capture-test` on a [virtual audio device](maintenance.md#audio-devices-on-the-runners), which shows that streams open and deliver packets, and the rest needs a person at a PC with audio devices.
