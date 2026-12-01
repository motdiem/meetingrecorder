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

Only `report.txt` needs to be sent. The `.wav` files hold what was said and played: keep or delete them. The report has no sound, file names or app names. It does have the names of audio devices, and a Bluetooth headset's name often includes its owner's, so read it before sending it.

## What to try

Everything is printed with the time since the start, to compare with what you did.

| To find out | Run | And |
| --- | --- | --- |
| What arrives while nothing plays | `1m` | Keep all sound off for 30 seconds, then play something |
| What happens when devices change | `5m` | Plug, unplug and switch headsets, and change the defaults in Windows' sound settings |
| Whether following the changes works | `5m --follow` | The same |
| Whether both outputs are recorded together | `1m` | First choose different default and communications outputs in Windows |
| How far the clocks drift | `2h` | Keep something playing |
| Whether recording changes a call | `5m`, with and without each option below | Be in a real call, and ask the others what they hear |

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

**Recording** has a line for each event. Lines that start with `Windows:` are what Windows announced. Every 10 seconds, each recording has a line with:

- `clock`: the device's own clock. `position` divided by `frequency` is in seconds.
- `pc-time`: the PC's clock at that moment, in units of 100 ns. How much `position` gains or loses against it is the device's drift.
- `frames received`: how much sound has arrived.
- `last packet`: the same two clocks, as given with the sound that arrived last.

**Summary** has for each recording:

- How much sound arrived, and how many packets Windows marked as silent, as following a gap, or as having no valid time.
- For an output, the seconds with and without another app playing, and what arrived in each: sound, only zeros, or no data. This shows what Windows delivers while nothing plays. An app counts as playing while it has a running stream, even a silent one, so close the call apps for that test. For a microphone, the seconds are not split.
- The device's clock and its packet times against the PC's clock, in parts per million, over the whole recording and over the 10-second intervals where both clocks agree within 0.1%. The second figure leaves out times when the device's clock stood still. Its effect over two hours is in milliseconds. To get the drift between two devices, subtract one figure from the other.

The line `this tool did not read for … ms` means that gaps around it may come from the tool, not from Windows.
