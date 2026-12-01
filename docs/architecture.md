# Architecture

A Cargo workspace with two crates:

| Crate | What it is |
| --- | --- |
| [`engine`](../crates/engine) | A library. Everything that calls Windows is here, and it knows nothing about any user interface. |
| [`encode-tone`](../crates/encode-tone) | An exe that uses the engine to encode a generated tone. |

## Engine

The interface is `Encoder`: create it with a path, write mono 16-bit samples at 48 kHz in chunks of any size, then finish. It writes AAC-LC at 96 kbps in an `.m4a` container, whatever the file name's extension.

The implementation uses the Media Foundation sink writer and the AAC encoder that comes with Windows. The file is not playable until `finish` returns, so a crash before then loses it.

An `Encoder` belongs to the thread that created it.

## Tests

Tests call the engine's public interface only. The encode test uses the real Windows encoder, then reads the file back with [Symphonia](https://github.com/pdeljanov/Symphonia), a decoder unrelated to Windows, so the test does not depend on Windows reading its own files correctly. Symphonia is a test dependency and is not in the exe.
