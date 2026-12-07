# Contributing

Use GitHub Issues for bugs and ideas. Open code and documentation changes from a fork against `main`. Describe the behavior, your test, and any upstream material used. Use synthetic character names, logs, builds, and saves. Keep private account data and logs out of issues, pull requests, and attachments.

Run `cargo fmt --all -- --check`, `cargo clippy --locked --all-targets -- -D warnings`, and `cargo test --locked` on Windows with the pinned Rust toolchain. The pull request workflow uses read-only repository access.

Keep page, step, and reward IDs when revising or translating a route. See the [route format](docs/route-format.md) before editing the bundled guide.

For native UI changes, use the [UI guide](docs/ui-guide.md) and [UI acceptance checklist](docs/ui-acceptance.md). Include evidence from the affected launch paths in your pull request.

Avery Fernandez maintains the upstream repository and publishes its official releases as OptimumAF. The [MIT license](LICENSE) permits redistribution and independently maintained forks. Use your own release identity for those builds.

We require signed copyright assignment coverage before merging copyrightable contributions. Contact OptimumAF through an issue or pull request to arrange a private signing channel. Keep agreements, legal names, employer approvals, employment details, and personal contact information out of public comments. See the [proposed assignment process](docs/contribution-assignment.md).
