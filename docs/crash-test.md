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

For each method, the tool starts five copies of itself at once. Each writes the sound as fast as it would be recorded, 10 ms at a time, and flushes its file to disk at each flush interval of sound. Four are killed, as a crash would end them, at one, two, three and four fifths of the length, plus 0.1, 0.35, 0.6 and 0.85 seconds, so that each kill comes at a different point between two flushes. The fifth finishes its file normally.

Each copy says what it has written and flushed, as it goes. After the kills, the tool recovers each file three ways:

- **Killed**: the file as the copy left it. What a copy had written is still saved when it is killed, because Windows already has it.
- **Power cut, end cut off**: only the part that had been flushed to disk before the last flush, as a power cut can leave it.
- **Power cut, end zeroed**: the same, with zeros in place of the rest, as Windows can leave a file whose length was saved but not its last data.

It saves each `.m4a` recovered from a killed copy, to listen to, and decodes each with [Symphonia](https://github.com/Symphonia/Symphonia), a decoder unrelated to Windows. It compares the result with the sound, 10 ms at a time, after the delay that the encoder adds at the start. What counts as kept is the sound from the start up to the first 10 ms that does not match. It also has Windows decode each file it saved, and the `mp4` files as they are, the way a Windows player would, to show that they play.

## The report

For each method and each copy, the report has when the copy was killed, how much it had written and flushed, and for each way of recovering:

- `kept`: the seconds of sound that the file holds from the start.
- `lost`: the seconds that had been written but were not kept.
- `then`: the seconds decoded after what was kept, which are not the sound. About 20 ms is normal: the last frame decodes properly only with the one after it. More means that the end of the file held something that was not the sound.

If a file could not be recovered or did not decode to its end, the line says why. For a file recovered from a killed copy, it then says how many seconds Windows decodes from it, encoder delay included, or why Windows does not decode it. Each method ends with how many bytes a second its finished file takes, and the longest flush.

At the end, a table has the most that each method lost, killed, in a power cut, and when it finished normally.

## What it cannot show

- It kills the process; it does not cut the power. The power cut cases assume that what was flushed is on the disk and nothing else is. That holds if the disk does what Windows asks when it flushes, and many do not say whether they do. On a real power cut, more than what was flushed can survive, but the tool counts on none of it.
- Windows also writes unflushed data to the disk on its own, usually within seconds, but promises no time. That is why the power cut cases count only what was flushed.
- A file whose end was zeroed can lose one more frame than a file that was cut, with methods that have no checksum: zeros that fill a frame cannot be told from sound. With `adts`, zeros that fill the last frame exactly cannot be noticed at all.
- The sound is generated, and all five copies of every method run at once on one disk. A slower disk, or one that is busy, takes longer to flush.
- Windows decodes each recovered file to its end, but only Symphonia's result is compared with the sound. The files recovered for a power cut are decoded only by Symphonia.
