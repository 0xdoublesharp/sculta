# Fast UV packing

Sculta's native CLI and MCP server can use the Rust `bin-packing` library for fast UV drafts. This build option requires Rust 1.99 or newer.

```sh
cargo build --locked --release -p sculta-cli -p sculta-mcp --features fast-uv
echo 'prop = box(2,1.5,1) | unwrap(angle=45, margin=0.01, fast=true)' |
  target/release/sculta eval --strict --out prop.glb
```

Use the same `unwrap(fast=true)` in MCP or call `sculta_core::uv::unwrap_lscm_fast` from Rust. Ordinary `unwrap()` keeps Sculta's multi-strategy layout search, including when the feature is enabled. The default CLI build excludes the optional dependency. The [character tool](../crates/sculta-character/README.md) enables it automatically.

Fast mode keeps Sculta's chart segmentation and parameterization. At each texture scale it rounds padded chart bounds outwards onto a million-unit grid and calls the library's MaxRects best-short-side-fit solver for a single square sheet. It accepts only complete layouts. Check the reported `util` and `inv` values before final export. A single heuristic can leave more unused texture space. A new layout also changes UV coordinates, so finalize the layout before painting or baking textures.

## Updating the solver

The optional dependency is declared in `crates/sculta-core/Cargo.toml` with only the `two-d` feature enabled. Cargo.lock pins a published version so other checkouts build without a sibling repository. For a compatible release, run `cargo update -p bin-packing`. For a new minor of a 0.x release, update the dependency constraint first.

To try unpublished changes locally, use Cargo's patch override with the directory containing the library's package manifest. Run without `--locked` for this local experiment. An override changes the dependency source in Cargo.lock. Leave that local lockfile change out of commits and run Cargo without the override to return to the published version.

```sh
lib="$(realpath ../0xdoublesharp/bin-packing/crates/bin-packing)"
cargo --config "patch.crates-io.bin-packing.path='$lib'" test \
  -p sculta-core -p sculta-lang -p sculta-character --features fast-uv
```

When comparing versions, use the same meshes, angles and margins. The 12 scripts in `UV_SUITE` in [the research benchmark](../bench/colab_autoresearch.py) cover parts ranging from a box to a swept rail. Check utilization, inverted triangles and padding alongside unwrap time. For a character, compare the same recipe and include layout retries in total generation time.
