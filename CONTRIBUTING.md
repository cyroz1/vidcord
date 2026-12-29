# Contributing to vidcord

[Open an issue](https://github.com/cyroz1/vidcord/issues) with the app version, OS or browser, steps to reproduce and what happened. For media issues, include the container and codecs if you know them. Remove personal paths from logs. For vulnerabilities, see [Security](SECURITY.md).

## Run locally

Clone the [repository](https://github.com/cyroz1/vidcord) and run commands from its root. Choose the editor you want to work on.

**Desktop** uses stable Rust, FFmpeg and FFprobe. Windows builds need the MSVC C++ tools and Windows SDK. See the [native guide](native/README.md) and [Linux build dependencies](.github/workflows/native.yml).

```sh
cargo run --locked --manifest-path native/Cargo.toml
```

**Browser** uses React, TypeScript and Vite. Use Node.js 20.19 or later in the 20.x series, or 22.13 and above.

```sh
npm ci
npm run dev
```

## Quality gates

Run the checks for the code you changed. CI treats Clippy warnings as errors.

### Desktop

```sh
cargo fmt --check --manifest-path native/Cargo.toml
cargo clippy --manifest-path native/Cargo.toml --release --locked --features e2e --all-targets -- -D warnings
cargo test --manifest-path native/Cargo.toml --release --locked --features e2e
cargo test --manifest-path native/Cargo.toml --release --locked --features e2e native_round_trip -- --ignored
```

### Browser and site

```sh
npm run lint
npm run typecheck
npm test
npm run build
npm run bundle:check
npm run e2e:web
```

For the hosted editor, run `npm run web:build`, review the generated files in `site/`, then run `npm run site:check` and `node scripts/check-site-generated.mjs`. See [browser tests](scripts/e2e/README.md) for fixture and browser setup. Test feedback changes with `node --test workers/feedback/test/index.test.js`.

## Submit changes

- Read [AGENTS.md](AGENTS.md) and the [architecture guide](docs/ARCHITECTURE.md). Target the active numbered branch for application work.
- Describe how you verified the change. Add a concise [changelog](CHANGELOG.md) entry for user-visible changes. Leave version numbers and release tags to the release process.
- For packaging, see the [build matrix](.github/workflows/build.yml) and [release signing guide](docs/RELEASE_SIGNING.md). Check versions with `npm run version:check` and file associations with `npm run assets:check`.

Thanks to [wvbzy](https://github.com/wvbzy) for suggesting output destinations and completion actions, and to [YABDP4Nitro](https://github.com/riolubruh/YABDP4Nitro) for documenting the Clips behavior behind the 100 MB preset. See [third-party notices](docs/THIRD_PARTY_NOTICES.md) for dependencies and licenses.
