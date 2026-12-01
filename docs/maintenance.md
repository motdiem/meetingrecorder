# Maintenance

## CI

[`ci.yml`](../.github/workflows/ci.yml) runs on every push to any branch, and on pull requests from forks. It builds and tests on each of these runners, and runs [mutation tests](#mutation-tests) on a third:

| Architecture | Runner | System |
| --- | --- | --- |
| x64 | `windows-2025` | Windows Server 2025 |
| ARM64 | `windows-11-arm` | Windows 11 |

Each of these checks formatting and lints, builds the release exes, reports their sizes in the run summary, keeps each as an artifact, runs the tests, and runs the exes. It also fails if an exe needs a Microsoft C or C++ runtime DLL, because each must carry its own (see [ADR 0004](adr/0004-one-portable-unsigned-exe.md)); the runners have those DLLs, so running the exes there would not show it.

Any rustc or clippy warning fails the run, and so do Cargo's lints and unused manifest keys. The clippy lints are set in `Cargo.toml`.

The build directory and downloaded crates are cached until a manifest, `Cargo.lock`, `.cargo/config.toml` or the Rust version changes, or GitHub evicts them after a week unused. This repository's own crates are always rebuilt. The cache is only a speedup: deleting it costs one slower run.

On a fork's pull request, GitHub may wait for a maintainer to approve the run.

The Rust version is `RUST_TOOLCHAIN` in the workflow. Actions are pinned to a commit, with the version in a comment.

## Mutation tests

The `mutants` job runs on `ubuntu-24.04` for every branch but `main`. [cargo-mutants](https://mutants.rs) makes one small change at a time to the lines of `crates/capture-test` that the branch changes against where it left `main`, such as `<` into `<=`, and runs that crate's tests. The job fails if they pass, and lists those changes, the survivors, in the run summary. A change that keeps the tests from ending counts as noticed.

For each survivor, strengthen a test, or exclude it in [`.cargo/mutants.toml`](../.cargo/mutants.toml) and say why there. Do not set `CARGO_BUILD_WARNINGS=deny` as the other jobs do: many changes leave something unused, and would count as not building instead of surviving. To run the same on a branch:

```
git diff origin/main...HEAD > target/branch.diff
cargo mutants --package capture-test --in-diff target/branch.diff
```

A run that passes does not show that the tests are complete. The tool:

- changes no numbers or strings, so it cannot tell whether a test depends on the value of `STEADY` in `drift.rs`. It does change the operators around them ([what it changes](https://mutants.rs/mutants.html)).
- does not move every boundary: `<` becomes `<=`, but `<=` does not become `<`.
- removes no single statement, only whole function bodies, and match arms where another arm covers everything.
- looks only at changed lines of the code. A branch that changes only tests, or weakens the test of code it leaves alone, passes unchecked.
- leaves out code for Windows (`pc.rs` and `main.rs`), and the engine.

The tool's version and its archive's SHA-256 are in the workflow. With all of `capture-test` changed, 271 mutants, the job takes about 4 minutes.

## The encoder on the runners

Windows Server does not always include Media Foundation, so it was an open question whether the x64 runner could encode. It can: on 2026-12-01 the encode test passed on both `windows-2025` and `windows-11-arm`, so the encoder tests run on both architectures.

## Audio devices on the runners

Neither runner has any: on 2026-12-01 `capture-test` found no device on `windows-2025` or `windows-11-arm`. CI therefore does not open a stream, and capture is checked by hand (see the [capture test](capture-test.md)).
