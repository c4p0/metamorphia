# Contributing

Before a pull request:

```sh
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check
```

## Sources

Parts of this project may be offered to EffectCraft, whose clean-room rules exclude anyone who
read GPL source for the feature. Don't read, copy or port GPL, LGPL or AGPL code for this project.
That includes openfx-misc, openfx-supportext, Natron and Film-Juicer. Running those programs is fine.

Good sources: papers, the OpenFX specification, and the headers and examples of
AcademySoftwareFoundation/openfx (BSD-3-Clause).
