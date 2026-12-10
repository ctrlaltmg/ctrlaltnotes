# Vaults written by released versions

Each folder was written by that release's own `ctrlaltnotes-core`, built from its git tag, and
is opened by `crates/core/tests/old_vaults.rs` with today's code. This is how the roadmap promise
"1.0 reads every vault made by an alpha or beta" is checked on every build.

* `vault/` is the vault exactly as the release wrote it (never edit it; the test works on a copy).
* `manifest.json` lists what the vault holds and the throwaway passwords and recovery key it was
  made with. They protect nothing but these test notes.

## Adding the next release

Add a folder for every new release; never regenerate an existing one. From a checkout of the
new release's tag, build the generator in `fixturegen/` against that tag's `crates/core`
(the `v2` feature turns on the features added in 0.1.0-alpha.2) and run:

```bash
cargo run --release --manifest-path fixturegen/Cargo.toml -- crates/core/tests/fixtures/vaults/<version> <version>
```
