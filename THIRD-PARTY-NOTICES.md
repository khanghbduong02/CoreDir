# Third-party notices

CoreDir is MIT licensed (see `LICENSE`). It uses these open-source components.
The full transitive dependency list with exact versions is in `Cargo.lock`
(253 packages at the time of writing).

| Component | Used for | License |
|---|---|---|
| `windows` 0.58 (Microsoft) | Win32 API bindings | MIT OR Apache-2.0 |
| `serde`, `serde_json` | JSON and data (de)serialization | MIT OR Apache-2.0 |
| `rarchive` 0.1.2 (by the author of rustyfiles) | ZIP, 7z and RAR reading | MIT |
| `tar` 0.4 | tar archives | MIT OR Apache-2.0 |
| `flate2` 1.x | DEFLATE (gzip, installer payload) | MIT OR Apache-2.0 |
| `zip` 0.6 | archive test fixtures only (dev-dependency) | MIT |
| `redb` 5.x | Versions database | MIT |
| `tantivy` | Content index | MIT |
| `pdf-extract` | PDF text layer extraction | MIT |
| `sha2` | SHA-256 hashing | MIT OR Apache-2.0 |
| `memmap2` | Read-only mapped name index | MIT OR Apache-2.0 |

Credit: the archive engine `rarchive` is MIT-licensed work by the author of the
rustyfiles project. CoreDir uses `rarchive` 0.1.2 as a crate; no rustyfiles
source was copied into this repository. rustyfiles itself was not installed on
the build PC and is not compared in the benchmarks (shown as `not measured`).

Each component's license text is in its crate package under the Cargo registry
(`%USERPROFILE%\.cargo\registry\src\`). Include this file with every binary
distribution.
