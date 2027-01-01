# Contributing to Moteur commun

Thank you for your interest! Report a bug or suggest an idea in the [issues](https://github.com/clacharm/moteur-commun/issues), in English or in French. The project is young and its design still moves, so please open an issue before starting a large change.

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
- **No game content.** Games depend on the engine, never the reverse. Resources, recipes and scenarios belong to the games.
- **Useful to both games.** Before adding a feature, read the [contracts with the games](docs/architecture-jeux.md) and the [specifications](docs/specifications.md).
- **Documented.** Every public item needs a documentation comment: the build refuses it otherwise. Unsafe code is forbidden.

## Languages and commits

- Code and commits in English.
- README, changelog and this guide in English.
- User interface, code documentation and design documents in French. If you do not write French, say so in the pull request.
- Commit messages follow [Conventional Commits](https://www.conventionalcommits.org/en/): `feat: …`, `fix: …`, `docs: …`.

## Security

Never post a secret or the details of a vulnerability in a public issue. Open an issue that only asks for a private way to get in touch.
