# Troubleshooting

The canonical setup and commands are in
[docs/DEVELOPMENT.md](https://github.com/JoeyHammoth/project-umbra/blob/main/docs/DEVELOPMENT.md).
This page is for when something does not behave.

## The published site is blank

The build must use the `/project-umbra/` base path, because a Pages project site
is served under the repository name. `web/vite.config.ts` sets it; a deployment
that serves from the root (Cloudflare Pages, say) sets `UMBRA_BASE=/` instead.
A blank page with a 404 on the bundle means the base and the host disagree.

## The dev server starts but the app never assembles

`npm run dev` compiles the wasm core first and then starts Vite. If the core
failed to compile, the page loads and never gets a handshake. Watch the terminal:
the wasm build prints its own error, and it is almost always one of these.

- **`can't find crate for core` / target missing** — add the target:
  `rustup target add wasm32-unknown-unknown`.
- **`wasm-bindgen` version mismatch** — the CLI must match the `wasm-bindgen`
  crate in `Cargo.lock`:
  `cargo install wasm-bindgen-cli --version 0.2.130 --locked`.
- **Stale glue beside a new `.wasm`** — delete `web/src/wasm/` and rebuild; it is
  generated and not committed.

## Results look like they are from the previous build

They should not be: the commit is compiled into every content key, so a reload
after a deploy starts from an empty cache instead of being answered by the
previous build's results. If you suspect the service worker instead, hard-reload
once (Chrome: hold Shift and reload). The worker is registered after the first
paint and only caches the shell.

## `npm run check:browser` cannot find Chrome

It takes `CHROME_PATH`. On Windows:

```bash
CHROME_PATH="/c/Program Files/Google/Chrome/Application/chrome.exe" npm run check:browser
```

It also needs a build first (`npm run build`), because it serves `dist/` and
drives the real bundle over CDP. A preview server already running is fine: pass
its URL as the argument.

## `cargo` is not found

Install the toolchain from rustup; nothing in this repository vendors a compiler.
The version is pinned by `rust-toolchain.toml`, so rustup selects it once it is
installed.

## The parity or golden test fails after a physics change

That is the gate doing its job. A changed golden dataset or oracle fixture is a
change to every reconstruction in the app, so review it as physics rather than as
fixture churn: regenerate with `cargo run -p umbra-cli -- golden`, and say in the
pull request what moved and why. The same applies to a changed flux-table digest.

## A CI gate fails that passes locally

Check that you ran the gate, not a narrower command. The licensing and asset
gates read files that unit tests never touch: a new file under `web/public/`,
`docs/assets/` or `crates/*/tests/` needs an entry in its register before it can
ship. The failure message names the line to add.
