# Contributing to Cairn Engine

Thank you for your interest in contributing to **Cairn Engine**! All contributions are welcome, from bug fixes and documentation improvements to new rendering and editor features.

## Getting Started

1. Fork the repository and create a feature branch from `main`.
2. Ensure you have a recent Rust toolchain installed (Rust 1.95+ / Edition 2024).
3. Run the test suite and build all workspace crates:
   ```bash
   cargo test --workspace
   cargo build --workspace
   ```

## Code Style & Guidelines

- Keep all code, comments, documentation, and commit messages in **English**.
- Format your code with `cargo fmt --all` before opening a pull request.
- Run `cargo clippy --workspace --all-targets` and address any new warnings.
- Keep PRs focused and small where possible.

## License

By contributing to Cairn Engine, you agree that your contributions will be licensed under the **Mozilla Public License 2.0 (MPL-2.0)** — see [LICENSE](LICENSE) for details.
