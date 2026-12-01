# Maintenance

## CI

[`ci.yml`](../.github/workflows/ci.yml) runs on every push to any branch, once on each runner:

| Architecture | Runner | System |
| --- | --- | --- |
| x64 | `windows-2025` | Windows Server 2025 |
| ARM64 | `windows-11-arm` | Windows 11 |

Each run checks formatting and lints, builds the release exe, reports its size in the run summary, keeps it as an artifact, runs the tests, and runs the exe. It also fails if the exe needs any C runtime DLL, because the exe must carry its own (see [ADR 0004](adr/0004-one-portable-unsigned-exe.md)); the runners have those DLLs, so running the exe there would not show it.

Pull requests from forks are not built.

The Rust version is `RUST_TOOLCHAIN` in the workflow. Actions are pinned to a commit, with the version in a comment.

## The encoder on the runners

Windows Server does not always include Media Foundation, so it was an open question whether the x64 runner could encode. It can: on 2026-12-01 the encode test passed on both `windows-2025` and `windows-11-arm`, so the encoder tests run on both architectures. The exe was 217 KiB for x64 and 214 KiB for ARM64.
