# Changelog

Notable changes to this project. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). No version has been released yet.

## [Unreleased]

### Added

- `sim_core`: simulated dates and durations in nanoseconds, and an agenda ordered by date, phase, priority, identifier and sequence.
- `sim_engine`: periodic systems, dated commands to enable or suspend them, pause, single step, resume, rational speed and direct run to a date.
- Tests for ordering, bounds, pause, speed and overflow.
- Specifications and roadmap, contracts with the two games, and plans for content and editors.
- Example content in TOML, not loaded by the engine yet.
- Checks run locally and in CI: formatting, Clippy, tests, coverage, dependency audit and secret scan.
- Contributing guide.
- GPL-3.0-or-later license.

### Changed

- README and changelog are now in English. The design documents stay in French.
