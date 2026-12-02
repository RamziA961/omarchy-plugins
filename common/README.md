# common

What airflow, halo and pulse share, so each plugin keeps only what's its
own. Each plugin is still its own binary, service and install; this is a
library they build against, from the workspace at the repo's root.

| Module | What's in it |
|---|---|
| `paths` | The XDG folders: config, state, and the runtime folder sockets live in |
| `sysfs` | Reading and writing sysfs files, and finding hwmon chips |
| `theme` | The Omarchy theme's `colors.toml`, and the yellow and red airflow and pulse warm through |
| `toml_file` | Reading a config or state file (a missing or broken one gives the defaults, with a warning), saving one atomically, and whole numbers for number settings |
| `testing` | For the plugins' tests only, behind the `testing` feature: throwaway folders and the check that a config template matches the defaults |

```bash
cargo test -p common       # from anywhere in the repo
cargo test --workspace     # every plugin
```
