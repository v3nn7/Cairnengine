# Winter cabin

A log cabin on a hill between snow-laden spruces, with a low sun.

```sh
cargo run --release -p cairn-editor -- --project examples/winter-cabin
cargo run --release -p cairn-app -- --project examples/winter-cabin
```

None of the models contains snow. Turn **Lighting > Snow** off to see them bare. In Play you leave footprints. See [snow](../../docs/SNOW.md).

`make_models.py` builds all models and the scene with plain Python and no packages:

```sh
python examples/winter-cabin/make_models.py
```
