# The iOS app does not prefetch message bodies on Wi-Fi

**Status:** open · **Severity:** low · **Found:** 2026-12-17 (iOS design spec check)

The phone-first design spec promised that bodies for the top 50 rows of the
Inbox home, People and To do load ahead of time on Wi-Fi. The app has no such
code. `AppStore.swift` saves a thread snapshot only when BK opens the thread
(`apps/ios/Sources/MXApp/AppStore.swift:582`). Nothing watches the network
type, and nothing walks the top rows to fetch threads.

Effect: offline, a thread that BK has not opened shows no body.

`apps/ios/DESIGN_SPEC.md` §3.6 now says what the code does. To build it, add a
Wi-Fi check (`NWPathMonitor`, not expensive and not constrained) and fetch the
top rows' threads into the cache after each refresh.
