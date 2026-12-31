# CoreDir Phase 0 baseline (File Explorer on the test PC)

Generated 2026-12-24T02:05:48Z from `bench-results/phase0-baseline.csv`.

Test PC: Intel(R) Core(TM) i9-14900KF (24/32 threads), 32 GB RAM, Patriot P400L 2000GB + Micron_5400_MTFDDAV480TGA, Microsoft Windows 11 Home, 26300.10251 26H2, en-US

First run: 2026-12-24T02:05:03Z. Rows in CSV: 77.

Memory is the private working set (Task Manager "Memory" column), sampled from outside the process. Median, min and max are over the runs of this CSV.

| Target | Version | Scenario | Metric | Unit | Median | Min | Max | Runs | Target limit | Status |
|---|---|---|---|---|---:|---:|---:|---:|---|---|
| explorer | explorer.exe 10.0.26100.10068 | open-100k | `open_ms` | ms | 534.1 | 498.05 | 565.37 | 5 |  |  |
| explorer | explorer.exe 10.0.26100.10068 | open-100k | `private_commit_mb` | MB | 446.477 | 435.281 | 467.512 | 5 |  |  |
| explorer | explorer.exe 10.0.26100.10068 | open-100k | `private_ws_mb` | MB | 191.984 | 176.805 | 212.129 | 5 |  |  |
| explorer | explorer.exe 10.0.26100.10068 | open-10k | `open_ms` | ms | 417.02 | 332.43 | 419.41 | 5 |  |  |
| explorer | explorer.exe 10.0.26100.10068 | open-10k | `private_commit_mb` | MB | 428.637 | 397.277 | 440.391 | 5 |  |  |
| explorer | explorer.exe 10.0.26100.10068 | open-10k | `private_ws_mb` | MB | 174.617 | 142.738 | 187.203 | 5 |  |  |
| explorer | explorer.exe 10.0.26100.10068 | open-1k | `open_ms` | ms | 414.81 | 332.79 | 421.59 | 5 |  |  |
| explorer | explorer.exe 10.0.26100.10068 | open-1k | `private_commit_mb` | MB | 424.953 | 392.445 | 440.43 | 5 |  |  |
| explorer | explorer.exe 10.0.26100.10068 | open-1k | `private_ws_mb` | MB | 167.336 | 137.02 | 186.137 | 5 |  |  |
| explorer | explorer.exe 10.0.26100.10068 | open-2k-photos | `open_ms` | ms | 442.88 | 381.79 | 530.61 | 5 |  |  |
| explorer | explorer.exe 10.0.26100.10068 | open-2k-photos | `private_commit_mb` | MB | 440.68 | 432.43 | 462.301 | 5 |  |  |
| explorer | explorer.exe 10.0.26100.10068 | open-2k-photos | `private_ws_mb` | MB | 170.715 | 163.59 | 195.617 | 5 |  |  |
| explorer | explorer.exe 10.0.26100.10068 | open-empty | `open_ms` | ms | 370 | 295.47 | 383.92 | 5 |  |  |
| explorer | explorer.exe 10.0.26100.10068 | open-empty | `private_commit_mb` | MB | 421.152 | 400.492 | 440.953 | 5 |  |  |
| explorer | explorer.exe 10.0.26100.10068 | open-empty | `private_ws_mb` | MB | 164.098 | 143.273 | 186.004 | 5 |  |  |
| files | not installed | status | `installed` | bool | 0 | 0 | 0 | 1 |  |  |
| rustyfiles | not installed | status | `installed` | bool | 0 | 0 | 0 | 1 |  |  |

## Notes per metric

- **open-100k / `open_ms` (explorer):** Shell.Application Open() to status bar showing the item count ('100,000 items')
- **open-100k / `private_commit_mb` (explorer):** explorer.exe private bytes (commit)
- **open-100k / `private_ws_mb` (explorer):** explorer.exe private working set (Task Manager Memory column) 200 ms after list ready
- **open-10k / `open_ms` (explorer):** Shell.Application Open() to status bar showing the item count ('10,000 items')
- **open-10k / `private_commit_mb` (explorer):** explorer.exe private bytes (commit)
- **open-10k / `private_ws_mb` (explorer):** explorer.exe private working set (Task Manager Memory column) 200 ms after list ready
- **open-1k / `open_ms` (explorer):** Shell.Application Open() to status bar showing the item count ('1,000 items')
- **open-1k / `private_commit_mb` (explorer):** explorer.exe private bytes (commit)
- **open-1k / `private_ws_mb` (explorer):** explorer.exe private working set (Task Manager Memory column) 200 ms after list ready
- **open-2k-photos / `open_ms` (explorer):** Shell.Application Open() to status bar showing the item count ('2,000 items')
- **open-2k-photos / `private_commit_mb` (explorer):** explorer.exe private bytes (commit)
- **open-2k-photos / `private_ws_mb` (explorer):** explorer.exe private working set (Task Manager Memory column) 200 ms after list ready
- **open-empty / `open_ms` (explorer):** Shell.Application Open() to status bar showing the item count ('0 items')
- **open-empty / `private_commit_mb` (explorer):** explorer.exe private bytes (commit)
- **open-empty / `private_ws_mb` (explorer):** explorer.exe private working set (Task Manager Memory column) 200 ms after list ready
- **status / `installed` (files):** not installed on this PC; baseline not measured (install the app on the test PC and add a runner)
- **status / `installed` (rustyfiles):** not installed on this PC; baseline not measured (install the app on the test PC and add a runner)
