# A test program can start itself again and again on a slow computer

**Status:** open. **Priority:** medium. **Area:** `core/cli` tests.

## What happens

`local_cli_autostart_refuses_to_spawn_during_supervised_hosting_drain` in
`core/cli/src/server.rs` sets a drain marker that is valid for 30 seconds. It
then starts its own test program with `MXR_TEST_SUPERVISED_DRAIN_SOCKET` set, to
run `supervised_drain_child_refuses_to_autostart_daemon`.

If the start of the program takes longer than the marker is valid, the child no
longer sees a drain. It starts the engine, which is the current program with the
argument `daemon`. In a test program, that argument is a filter for test names.
The copy thus runs every test with "daemon" in its name, still with the variable
set, and starts the next copy.

On 27 December 2026 this chain ran on a Mac on which the first start of a new
program took up to 13 seconds. It continued after the test run had ended, until
its processes were killed by hand.

## Proposed fix

- Make the marker valid for longer than a test run can take.
- In the child test, stop with a failure if the marker is not active, before the
  call that can start the engine.

## Done when

With a marker that is no longer valid, the child test fails and no process with
the argument `daemon` starts.
