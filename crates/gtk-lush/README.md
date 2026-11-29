# GTK Lush

GTK Lush is the in-tree staging area for extracting LushText's hardened
GTK4/Libadwaita patterns into small, independently adoptable Rust crates.

The family is governed by [GOVERNANCE.md](GOVERNANCE.md) and the umbrella
vision in `docs/next/gtk-lush.md`. The current family members are functional
in-tree `0.0.0` APIs for LushText's stable internal platform:

- `gtk-lush-signals`
- `gtk-lush-settle`
- `gtk-lush-tasks`
- `gtk-lush-viewport`
- `gtk-lush-widgets`
- `gtk-lush-proof-harness`

The companion `cargo-gtk-proof` binary (`crates/cargo-gtk-proof`) and the GTK
axiom probe/sample crate `gtk-lush-axioms` (`crates/gtk-axioms`, `publish = false`)
are workspace verification tools outside the GTK Lush family. `cargo-gtk-proof`
may consume proof family crates, schemas, and LushText smoke artifacts while
leaving the family crates as independently adoptable leaves.

They are workspace APIs, not stable external dependencies. Publication,
`0.1.0` release preparation, repository graduation, or LushText migration to
published GTK Lush crates require a future maintainer-approved proposal that
refreshes the evidence and satisfies the dormant gates in `GOVERNANCE.md`.
Current baseline evidence lives in `docs/gtk-lush-adoption/`.

Run the family-specific checks with:

```sh
invowk cmd check gtk-lush-policy
invowk cmd gtk-lush adoption
invowk cmd gtk-lush adoption-lab
invowk cmd gtk-lush stock-fixtures
invowk cmd gtk-lush matrix
invowk cmd gtk-lush doctests
invowk cmd gtk-lush examples
invowk cmd gtk-lush msrv
invowk cmd gtk-lush api-advisory
invowk cmd gtk-axioms
```
