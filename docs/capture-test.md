# Capture test

`capture-test.exe` records the microphone, the default output and, when it is a different device, the communications output, each to its own file. It also writes a report on how Windows behaved, to send back. It mixes nothing and is not the recorder.

## Run it

It is one exe, with nothing to install. Use the ARM64 one on a PC with an ARM processor, and the x64 one otherwise.

1. Put `capture-test.exe` in a folder with free space. Each device takes about 350 MB an hour at 48 kHz, and more at higher rates.
2. In that folder, open a terminal and run, for a five-minute test:

   ```
   .\capture-test.exe 5m
   ```

3. Wait until it prints where the report is. Do not let the PC sleep meanwhile.

The length is in seconds (`30s`), minutes (`5m`) or hours (`2h`), up to `3h`. Each run writes to a new folder, `capture-test-1`, then `capture-test-2`, and so on, and never replaces anything. `--out <folder>` chooses another new folder.

To stop early, press Ctrl+C. The report then has no summary, and up to the last 10 seconds of each recording may be missing.

Only `report.txt` needs to be sent. The `.wav` files hold what was said and played: keep or delete them. The report has no sound, file names or app names, except in the names of audio devices. Those can hold a person's name, as Bluetooth headsets' often do, or an app's, if the app adds a device of its own. Read the report before sending it.

## What to try

Each event is printed with the time since the start, to compare with what you did.

| To find out | Run | And |
| --- | --- | --- |
| What arrives while nothing plays | `1m` | Keep all sound off for 30 seconds, then play something |
| What happens when devices change | `5m` | Plug, unplug and switch headsets, and change the defaults in Windows' sound settings |
| Whether following the changes works | `5m --follow` | The same |
| Whether both outputs are recorded together | `1m` | First choose different default and communications outputs in Windows |
| How far the clocks drift | `2h` | Keep something playing |
| Whether recording lowers other apps' volume | `1m`, with and without each option below | Play music, with no call, and follow the steps below |
| Whether recording changes a call | `5m`, with and without each option below | Be in a real call, and follow the steps below |

Windows can lower the volume of other apps when an app opens a stream on a communications device. Only the person at this PC hears that, so listen for it yourself, with the same music or voice before, during and after each run:

1. Write down what is chosen in **Sound settings** > **More sound settings** > **Communications**. With "Do nothing", Windows lowers no volume, so choose one that reduces it for steps 2 and 3.
2. Play music with no call, and run the test. Listen for a drop in volume when it starts, and look at the volume mixer. With a Bluetooth headset, run it again with `--no-microphone` and with a wired or built-in microphone: opening the headset's own microphone usually switches it to its call mode, which changes how the music sounds without Windows lowering any volume.
3. Do the same in a call. A call app may already have lowered the volume of others, which can hide the recorder's effect, so this does not replace step 2. Ask the other participants what they hear too: that shows whether the microphone sounds different to them.
4. Choose the old setting again, and write down which run each observation belongs to. The report has the settings, but cannot tell whether a volume changed.

These options change how the streams are opened, to compare their effect on a call:

| Option | Effect |
| --- | --- |
| `--category <name>` | Gives the streams a category: `other`, `communications`, `media` or `speech`. Without it, none is set. |
| `--raw` | Asks for sound that Windows has not processed. Without `--category`, the category is `other`. |
| `--by-id` | Gets each device by its identifier instead of by its role |
| `--communications-microphone` | Records the microphone that Windows uses for calls |
| `--no-microphone` | Records the outputs only |
| `--no-outputs` | Records the microphone only |

With `--follow`, a source moves to the new device when its default changes, and a lost source is tried again every second. Each move starts a new recording, with the next number. Without `--follow`, each source stays with its first device, and a lost one stays lost.

## The report

**Stream settings** are those used for the run.

**Devices** gives each device a number, which the rest of the report uses.

**Recording** has a line for each event. Those with `Windows:` after the time are what Windows announced, at the time it did. One announced while the tool was busy comes after lines with a later time.

A line says when Windows marks a break in the sound. That can be lost sound, but Windows also marks the first packet of a stream, and perhaps the first after a silence. After 100 in a recording, they are only counted.

Every 10 seconds, each recording has a line with:

- `clock`: the device's own clock. `position` divided by `frequency` is in seconds.
- `pc-time`: the PC's clock at that moment, in units of 100 ns. How much `position` gains or loses against it is the device's drift.
- `frames received`: how much sound has arrived.
- `last packet`: the same two clocks, as given with the last packet that had a valid time.

**Summary** has for each recording:

- How much sound arrived, and how many packets Windows marked as silent, as following a break, or as having no valid time.
- For an output, the seconds with and without another app playing, and what arrived in each: sound, only zeros, or no data. This shows what Windows delivers while nothing plays. An app counts as playing while one of its processes has a running stream, even a silent one, so close the call apps for that test. The tool looks every 100 ms, or later when it is busy, so it can miss a sound of under half a second. A second in which an app starts or stops is counted apart. If looking fails, or the tool is busy for half a second or more, whether an app was playing is not known for that second. The next second is counted the same way, because sound can arrive a little late. For a microphone, the seconds are not split.
- The device's clock and its packet times against the PC's clock, in parts per million, from the second reading to the last, and over the intervals between readings where both clocks agree within 0.5%. Readings are 10 seconds apart, or more if one failed or the tool was busy. The first one is left out, so a recording of under 20 seconds has too few. The effect of the second figure over two hours is in milliseconds. To get the drift between two devices, subtract one figure from the other.
- The most that the device's clock lost and gained in one interval. Use the figures only if both are a few milliseconds or less. In 10 seconds, a stop or jump of under 50 ms is not left out of the second figure, and over a longer interval even a longer one is not. If either is more, look at the 10-second lines first, to see whether the clock stopped, jumped or only jitters. After a long time with no packets, the packet times can show more without any stop, because ordinary drift adds up.

The line `this tool did not read for … ms` means that breaks around it may come from the tool, not from Windows, and that the tool did not see what apps played meanwhile.
