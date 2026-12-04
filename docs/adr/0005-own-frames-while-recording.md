# Own frames while recording, an .m4a when it stops

An ordinary `.m4a` is unplayable until it is finished, so a crash loses the whole recording. While recording, the app therefore writes the encoder's AAC frames to a file of its own: an `MRFRAME1` header and the AudioSpecificConfig, then each frame with its length and a CRC-32. It flushes the file to disk every second. On stop, or on the next launch after a crash, it writes the frames up to the first that is cut short or fails its check into an `.m4a`, without encoding them again.

[`crash-test`](../crash-test.md) chose it. A killed writer lost at most 0.07 s, and a power cut at most 0.96 s. An ADTS stream from Media Foundation lost as little, but it has no checksum, so recovery cannot tell sound from zeros or other leftovers that fill a frame. With own frames, the app also decides when each frame reaches the file, where with ADTS the sink writer does. Fragmented MP4 lost up to 0.7 s more, because it keeps back the fragment it is building, and made files 7% bigger.

The cost is a format of our own: nothing plays the file until it becomes an `.m4a`, and the app must keep reading `MRFRAME1` files as long as one may be left over from a crash.
