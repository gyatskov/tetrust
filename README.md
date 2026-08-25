# tetrust

![tetrust screenshot](./tetrust.png)

Slightly over-engineered and rude Tetris built on bevy 0.20.

 * (somehow) scales with window
 * Scoreboard w/ persistence
 * Auto-repeat
 * wasm target

## Build and run

```
# Linux / MacOS
cargo run --features bevy/dynamic_linking --release

# Windows
cargo run --release
```

Add `-- --start` to skip the main menu and boot into a game right away.

## Git hooks (optional)

Enable the repository's Git hooks once per clone:

```
git config core.hooksPath .githooks
```

The pre-commit hook checks formatting with `cargo fmt --all -- --check`. The
pre-push hook runs `cargo test` before each push.

## High scores

Enter a name and press Enter on the game-over screen to save your score. The
scoreboard keeps the top 10 scores. Bevy's settings system stores scores in
the platform's preferences folder on native builds and in browser local storage
on the web.

## Web (wasm)

Requires the wasm target. You can use [trunk](https://trunkrs.dev) to host:

```
rustup target add wasm32-unknown-unknown
cargo install trunk
```

Run a dev server (opens the game in the browser):

```
trunk serve --open web/index.html
```

Build static files for deployment (output in `web/dist`):

```
trunk build --release web/index.html
```

### Hosting with python http.server (without trunk)

Requires [wasm-bindgen-cli](https://crates.io/crates/wasm-bindgen-cli); its version
must match the `wasm-bindgen` crate in `Cargo.lock`:

```
cargo install wasm-bindgen-cli --version 0.2.128
```

Generate the JS bindings and serve:

```
cargo build --target wasm32-unknown-unknown --profile wasm-release
wasm-bindgen --target web --out-dir web/dist target/wasm32-unknown-unknown/wasm-release/tetrust.wasm
cp web/standalone.html web/dist/index.html
python3 -m http.server -d web/dist 8000
```

Open http://localhost:8000 in the browser.
