# Native Rust, calling Windows directly

The app runs during interviews that cannot be repeated, on a laptop that is also running a video call, so it must be small, start in under a second and stay out of the way. We write it in Rust and call Windows through the `windows` crate, with no browser engine and no .NET runtime. C++ would give the same footprint without Rust's memory safety. Electron and .NET would be quicker to build in, but are too large and slow for this.

The cost is that `unsafe` is unavoidable wherever we call Windows. It stays inside the engine, behind an interface that is safe to use.
