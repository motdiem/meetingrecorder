# Maintenance

## CI

[`ci.yml`](../.github/workflows/ci.yml) runs on every push to any branch, and on pull requests from forks. It builds and tests on each of these runners, and runs [mutation tests](#mutation-tests) on a third:

| Architecture | Runner | System |
| --- | --- | --- |
| x64 | `windows-2025` | Windows Server 2025 |
| ARM64 | `windows-11-arm` | Windows 11 |

Each of these checks formatting and lints, builds the release exes, reports their sizes in the run summary, keeps each as an artifact, runs the tests, and runs the exes. It runs [`crash-test`](crash-test.md) for two minutes, puts its report in the run summary, and fails if a copy failed to write or the last did not finish. It runs `capture-test` with each option, and checks that the report states the settings that the option should give, and that wrong command lines are refused. It also fails if an exe needs a Microsoft C or C++ runtime DLL, because each must carry its own (see [ADR 0004](adr/0004-one-portable-unsigned-exe.md)); the runners have those DLLs, so running the exes there would not show it.

Any rustc or clippy warning fails the run, and so do Cargo's lints and unused manifest keys. The clippy lints are set in `Cargo.toml`.

The build directory and downloaded crates are cached until a manifest, `Cargo.lock`, `.cargo/config.toml` or the Rust version changes, or GitHub evicts them after a week unused. This repository's own crates are always rebuilt. The cache is only a speedup: deleting it costs one slower run.

On a fork's pull request, GitHub may wait for a maintainer to approve the run.

The Rust version is `RUST_TOOLCHAIN` in the workflow. Actions are pinned to a commit, with the version in a comment.

## Mutation tests

The `mutants` job runs on `ubuntu-24.04` for every branch but `main`. [cargo-mutants](https://mutants.rs) makes one small change at a time to the lines of `crates/capture-test` and `crates/crash-test` that the branch changes against where it left `main`, such as `<` into `<=`, and runs that crate's tests. The job fails if they pass, and lists those changes, the survivors, in the run summary. A change that keeps the tests from ending counts as noticed.

For each survivor, strengthen a test, or exclude it in [`.cargo/mutants.toml`](../.cargo/mutants.toml) and say why there. Do not set `CARGO_BUILD_WARNINGS=deny` as the other jobs do: many changes leave something unused, and would count as not building instead of surviving. To run the same on a branch:

```
git diff origin/main...HEAD > target/branch.diff
cargo mutants --package capture-test --package crash-test --in-diff target/branch.diff
```

A run that passes does not show that the tests are complete. The tool:

- changes no numbers or strings, so it cannot tell whether a test depends on the value of `STEADY` in `drift.rs`. It does change the operators around them ([what it changes](https://mutants.rs/mutants.html)).
- does not move every boundary: `<` becomes `<=`, but `<=` does not become `<`.
- removes no single statement, only whole function bodies, and match arms where another arm covers everything.
- looks only at changed lines of the code. A branch that changes only tests, or weakens the test of code it leaves alone, passes unchecked.
- leaves out code for Windows (`capture-test`'s `pc.rs` and `main.rs`, and `crash-test`'s `writer.rs`), `crash-test`'s `main.rs` and `trials.rs`, which start and kill writers, and the engine.

The tool's version and its archive's SHA-256 are in the workflow. With all of `capture-test` changed, 271 mutants, the job takes about 4 minutes. All of `crash-test`, 443 mutants, took 13 minutes on 2026-12-04, within the job's 30-minute limit.

## The encoder on the runners

Windows Server does not always include Media Foundation, so it was an open question whether the x64 runner could encode. It can: on 2026-12-01 the encode test passed on both `windows-2025` and `windows-11-arm`, so the encoder tests run on both architectures.

## Audio devices on the runners

Neither runner has any: on 2026-12-01 `capture-test` found no device on `windows-2025` or `windows-11-arm`. On both, the job that builds the exes runs `capture-test` without one.

Another job, `x64, with an audio device`, runs on `windows-2025` after the builds. It downloads the `capture-test.exe` they kept, installs [VB-CABLE](https://vb-audio.com/Cable/), a virtual device with an input and outputs, and records for five seconds twice, with different options. It fails unless each report says that the default output was opened and has a summary, each stream that was opened recorded something, and no stream failed on the way.

This shows that `capture::wasapi` can list devices and find the defaults, open the output by loopback by role and by identifier, with and without stream properties, read packets, and convert a real device's format. It does not show:

- That sound is recorded correctly. Windows gives this runner's loopback streams only zeros, even while a tone plays and the device's own level meter moves. A separate C# reader got the same zeros, so this is not the engine's doing.
- Anything about the microphone, which Windows refuses to open here (access is denied). It refused the C# reader too. The job does not change the runner's privacy settings, and does not check the microphone unless it opens.
- A category other than `other`: Windows refuses the loopback stream with any of the rest (0x80070057), for the C# reader too. Whether that is so on a PC is not known.
- Changes of device, or how real hardware and its drivers behave. Those need a person at a PC (see the [capture test](capture-test.md)).

### The driver

[`install-audio-device.ps1`](../.github/scripts/install-audio-device.ps1) downloads the driver from its vendor, and stops unless the file has the SHA-256 recorded in the script and the driver is signed by Microsoft. No certificate is added, and nothing in the download is run except the driver itself. The script creates the device through Windows' own functions, so it needs no `devcon.exe` and no third-party action. It is for a runner, which is thrown away after the job: do not run it on a PC.

The job has no secrets, a token that can only read the repository, and comes after the exes are kept. It is not fully isolated: like any job, it can reach the Actions cache and the artifacts of its own run through the runner, and a driver has full control of the runner. The SHA-256 is what limits that risk to the one file that was looked at.

If the vendor replaces the file, the job fails with its new SHA-256. Do not just copy that in. Download the file, read the `.inf` and see what else changed, and then record the URL and the SHA-256. If the vendor's site is down, the job fails too, and can be run again later.

VB-CABLE is donationware. Its licence does not allow it to be part of another program's installer, so it must not be shipped with the app. It is not stored in this repository.
