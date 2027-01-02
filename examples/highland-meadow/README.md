# Highland meadow

An open hillside above a wooded gorge, with a rock wall, pastures and hills up to the horizon.

```sh
cargo run --release -p cairn-editor -- --project examples/highland-meadow
```

It uses the `Highland` landform of the forest landscape. Any seed gives a new variation. In the
editor choose **GameObject > Scene -> Highland meadow**, or **Switch to highland meadow** in the
Lighting panel of an existing forest. The player can walk the inner 768 m square. The rock wall and
the hills behind it are scenery.

Render a still with `cargo run --release -p cairn-render --example vista -- examples/highland-meadow/meadow.cairn meadow.png --frames 30`.
