# One portable unsigned exe per architecture

We ship one exe for x64 and one for ARM64, with no installer. Updating means replacing the file, and removing the app never touches recordings. To need nothing else on the PC, the exe links the C runtime statically. It is unsigned, because a certificate costs money and upkeep that a small free tool does not justify.

The cost is that SmartScreen may warn the first time a downloaded copy runs, and that Smart App Control may block it. If it does, the options are a certificate or the Microsoft Store. Asking users to turn the protection off is not one of them.
