# Contributing to Simwright

Thank you for your interest! Report a bug or suggest an idea in the [issues](https://github.com/clacharm/simwright/issues), in English or in French. The project is young and its design still moves, so please open an issue before starting a large change.

Contributions are published under [GPL-3.0-or-later](LICENSE).

## Set up

You need Rust (the stable toolchain is selected by `rust-toolchain.toml`) and [uv](https://docs.astral.sh/uv/) for the commit hooks.

```bash
cargo install --locked cargo-deny cargo-llvm-cov
uvx pre-commit install
```

## Propose a change

1. Fork the repository and create a branch.
2. Make one change at a time, with its tests.
3. Run all the checks (below).
4. Add a line to [CHANGELOG.md](CHANGELOG.md) if users of the project will notice the change.
5. Open a pull request to `main`. It is merged once the CI is green and the review is done.

## Checks

```bash
scripts/ci.sh
```

The script runs three groups, which you can also run one at a time:

| Command | What it checks |
|---|---|
| `scripts/ci.sh controles` | Build, API documentation, formatting, Clippy and tests |
| `scripts/ci.sh couverture` | At least 70% of lines covered by tests |
| `scripts/ci.sh failles` | Known vulnerabilities, licenses and sources of dependencies |

The CI runs the same checks and scans the whole history for secrets.

## Rules of the project

- **Deterministic.** The same inputs give the same events in the same order. Use fixed-size integers, checked arithmetic and ordered collections. Never depend on the system clock or on hash order.
- **No display.** The engine runs without a window and does not depend on Bevy or on any other interface.
- **Independent.** Applications know the engine; the engine knows no application. Names, resources, recipes, scenarios and rules of a given world belong to the application.
- **Generic.** Before adding a feature, read the [rules for applications](docs/architecture-clients.md) and the [specifications](docs/specifications.md). A mechanism belongs here if it stays true in another world.
- **Documented for users.** People and agents must be able to use the engine without reading its code. Every public item needs a documentation comment, and [USING.md](docs/USING.md) must explain every function of the clock, stocks and content. The tests refuse it otherwise, and they run every example of the guide.
- **Tested.** Cover the normal case, the limits and the refusals. A fix starts with a test that fails.
- Unsafe code is forbidden.

After a change to the public API, update the [index](docs/API.md):

```bash
UPDATE_API=1 cargo test -p simwright --test documentation
```

## Translate

You do not need to know Rust to translate the texts.

The engine has three folders of texts: `crates/sim_engine/locales`, `crates/sim_resources/locales` and `crates/sim_industry/locales`. In each of them:

1. Copy `en.toml` to a file named after your language, such as `de.toml` or `es.toml`.
2. Set `locale` to the same code and translate the text on the right. Keep the keys, and keep the names in braces, such as `{count}`; you may move them.
3. Add the file to the `LOCALES` list in the `src/lib.rs` next to that folder, like the others.
4. Run `cargo test --workspace`: it names every missing text.

## Languages and commits

- Code and commits in English.
- README, changelog and this guide in English.
- Texts shown to users go in the language files, in English and French.
- Code documentation and design documents in French. If you do not write French, say so in the pull request.
- Commit messages follow [Conventional Commits](https://www.conventionalcommits.org/en/): `feat: …`, `fix: …`, `docs: …`.

## Security

Never post a secret or the details of a vulnerability in a public issue. Open an issue that only asks for a private way to get in touch.
