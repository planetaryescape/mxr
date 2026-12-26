# Line coverage is below the 90% floor

**Status:** open · **Severity:** low · **Found:** 2026-12-25 (hand-run CI)

The Coverage job fails when somebody runs it by hand: 88.97% of lines, and the
floor is 90%. The run before it, on 2 December, gave 84.6%. The job is not a
required check, and it runs only for a change to the workflow files, so nobody
sees the failure.

Either add tests until the floor holds and run the job on main each week, or
set the floor to a value that is true today and raise it from there.
