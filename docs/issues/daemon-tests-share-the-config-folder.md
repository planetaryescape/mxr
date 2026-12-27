# Daemon tests share one config folder

Status: open. Reproduced on `main` at `4f6ea4f8b`, 25 December 2026.

`dry_run_and_send_permission_separation_hold_for_draft_sync`
(`core/daemon/src/handler/tests/draft_auto_sync.rs`) can fail with
`failed to read config file at …/config/config.toml`.

It calls `mutate_config`, which writes the real config file, but it has no
config folder of its own. Other tests set `MXR_CONFIG_DIR` for the whole process
with `temp_env` and remove their temporary folder when they end. When one of
them runs at the same moment, this test uses a folder that is on its way out.

A run of all tests hits this rarely. These three tests alone hit it almost
every time: 181 of 191 runs on `main`.

```bash
scripts/cargo-test --locked -p mxr --lib -- --test-threads=3 \
  dry_run_and_send_permission_separation \
  a_config_change_saves_the_file \
  update_llm_config_persists
```

There is a second effect. When no other test has set the variable, this test
writes to the config of the development profile on the computer that runs it,
and leaves `safety_policy = "draft-only"` there.

## Fix

Give the test its own folder with `temp_env`, as its neighbours do. `temp_env`
holds a lock, so the two can then not overlap. A guard would close the class:
`mutate_config` in a test build could refuse to write when `MXR_CONFIG_DIR` is
not set.
