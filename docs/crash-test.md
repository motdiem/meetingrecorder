# Crash test

`crash-test.exe` finds out how much of a recording each way of writing it loses when the app is killed or the PC loses power, and whether what is left can still become an ordinary `.m4a`. It writes a generated sound, not a real recording, and is not the recorder.

## Run it

It is one exe, with nothing to install. Use the ARM64 one on a PC with an ARM processor, and the x64 one otherwise. In a folder with free space, open a terminal and run, for recordings of two minutes:

```
.\crash-test.exe 2m
```

The length is in seconds (`30s`), minutes (`5m`) or hours (`1h`), from `10s` to `1h`. The test takes as long as one recording, plus the time to decode them all. Each run writes to a new folder, `crash-test-1`, then `crash-test-2`, and so on, and never replaces anything. `--out <folder>` chooses another new folder.

The files are flushed to disk every second. `--flush <length>` flushes them less often, for example `--flush 5s`.

## What it does

It tries four methods. Each turns the sound into AAC-LC at 96 kbps with the encoder that comes with Windows, and none encodes it again to recover it.

| Method | How it writes | How it is recovered |
| --- | --- | --- |
| `own-frames` | The encoder's frames, with no container. Each frame is written as soon as the encoder gives it, with its length and a CRC-32. | The frames up to the first that is cut short or fails its check, put into an `.m4a`. |
| `fragmented-mp4` | Media Foundation's fragmented MP4 sink, through the sink writer. | The frames of each whole fragment, put into an `.m4a`. |
| `adts` | Media Foundation's ADTS sink, which puts a header before each frame. | The frames with a whole header, put into an `.m4a`. |
| `mp4` | Media Foundation's MP4 sink, as the engine first used it. | None: the file is taken as it is. This is the method to improve on. |

For each method, the tool starts five copies of itself at once. Each writes the sound as fast as it would be recorded, 10 ms at a time, and flushes its file to disk at each flush interval of sound. Four are killed, as a crash would end them, at one, two, three and four fifths of the length, plus 0.1, 0.35, 0.6 and 0.85 seconds, so that each kill comes at a different point between two flushes. Each copy keeps its own time from when it started, so these points are not exact: the report shows what each had written and flushed when it was killed. The fifth finishes its file normally.

Each copy says what it has written and flushed, as it goes. After the kills, the tool recovers each file three ways:

- **Killed**: the file as the copy left it. What a copy had written is still saved when it is killed, because Windows already has it.
- **Power cut, end cut off**: only the part that had been flushed to disk before the last flush, as a power cut can leave it.
- **Power cut, end zeroed**: the same, with zeros in place of the rest, as Windows can leave a file whose length was saved but not its last data.

It saves each `.m4a` recovered from a file as its copy left it, to listen to, except with `mp4`, whose file is the `.m4a`, and decodes each with [Symphonia](https://github.com/pdeljanov/Symphonia), a decoder unrelated to Windows. It compares the result with the sound, 10 ms at a time, after the delay that the encoder adds at the start. What counts as kept is the sound from the start up to the first 10 ms that does not match. It also has Windows decode each file it saved, and the `mp4` files as they are, the way a Windows player would, to show that they play.

## The report

For each method and each copy, the report has when the copy was killed, how much it had written and flushed, and for each way of recovering:

- `kept`: the seconds of sound that the file holds from the start.
- `lost`: the seconds that had been written but were not kept.
- `then`: the seconds decoded after what was kept, which are not the sound. About 20 ms is normal: the last frame decodes properly only with the one after it. More means that the end of the file held something that was not the sound.

If a file could not be recovered or did not decode to its end, the line says why. For a file as its copy left it, it then says how many seconds Windows decodes from it, or why Windows does not decode it. The fifth copy's line says whether it finished: one that failed, or did not end in time, did not. Each method ends with how many bytes a second its finished file takes, and the longest flush.

At the end, a table has the most that each method lost, killed, in a power cut, and when it finished normally.

## Results

On 2026-12-04, CI ran it twice on each of GitHub's runners, `windows-2025` (x64) and `windows-11-arm` (ARM64), with recordings of two minutes flushed every second. The two runs agree to within 0.1 s. The most that the second run lost, in seconds:

| Method | Killed, x64 | Killed, ARM64 | Power cut, x64 | Power cut, ARM64 | Bytes a second |
| --- | --- | --- | --- | --- | --- |
| `own-frames` | 0.070 | 0.070 | 0.880 | 0.960 | 12,283 |
| `fragmented-mp4` | 0.650 | 0.700 | 1.420 | 1.510 | 13,095 |
| `adts` | 0.090 | 0.090 | 0.870 | 0.920 | 12,329 |
| `mp4` | 96.790 | 96.810 | 96.790 | 96.810 | 12,195 |

- `mp4` loses all that was written: the file has no index until it is finished, and neither Symphonia nor Windows opens it.
- `own-frames` and `adts` lose under 0.1 s when killed, which is about what the encoder holds back. In a power cut, they lose up to what came after the last flush as well, so under a second.
- `fragmented-mp4` keeps only whole fragments, so it loses up to 0.7 s more, and its file is 7% bigger.
- Every file recovered from a killed copy opens in Windows, which decodes the sound that was kept and the few milliseconds after it.
- Cutting the end off and zeroing it lost the same, except once with `adts`, on ARM64, where the zeroed file lost 20 ms more: about one frame, filled with zeros that could not be told from sound.
- No method finished with a loss. A flush took at most 0.4 ms on x64, and up to 32 ms on ARM64.

How often to flush is the trade. In a power cut, the loss is up to the time since the last flush, plus what the method holds back: the encoder's frames, and with `fragmented-mp4` the fragment it is building. Flushing more often shortens only the first part, and costs more flushes. Only flushing every second was measured: it kept the loss of `own-frames` and `adts` under a second, and cost at most 32 ms a second.

## Recommendation

`own-frames`, flushed every second. It loses as little as `adts`, and much less than `fragmented-mp4`. Its checksum stops the recovery at the first frame that the disk did not keep whole, where `adts` relies on the next header to start, and cannot tell sound from zeros, or other leftover data, that fill a frame. And the recorder decides when each frame reaches the file, where with `adts` the sink writer does.

The cost is a format of its own, which nothing plays until it is recovered into an `.m4a`. The app will write its recordings this way: [ADR 0005](adr/0005-own-frames-while-recording.md) records the decision.

## What it cannot show

- It kills the process; it does not cut the power. The power cut cases assume that what was flushed is on the disk and nothing else is. That holds if the disk does what Windows asks when it flushes, and many do not say whether they do. On a real power cut, more than what was flushed can survive, but the tool counts on none of it.
- Windows also writes unflushed data to the disk on its own, usually within seconds, but promises no time. That is why the power cut cases count only what was flushed.
- A file whose end was zeroed can lose one more frame than a file that was cut, with methods that have no checksum: zeros that fill a frame cannot be told from sound. With `adts`, zeros that fill the last frame exactly cannot be noticed at all.
- The sound is generated, and all five copies of every method run at once on one disk. A slower disk, or one that is busy, takes longer to flush.
- The results come from GitHub's runners, whose disks are virtual. A flush there shows little about the disk of a laptop.
- Windows decodes each recovered file to its end, but only Symphonia's result is compared with the sound. The files recovered for a power cut are decoded only by Symphonia.
