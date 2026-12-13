# src/bootstrap/workers/

Foreground bridges for background work owned by the app shell.

## Files

| File | Responsibility |
|------|----------------|
| `refresh.rs` | Starts the refresh coordinator thread, bridges `RefreshEvent` back to the GPUI foreground executor, and sends startup refresh requests. |
| `clipboard.rs` | Owns the bounded clipboard worker; runs `xclip` / `xsel` / `wl-copy` / `pbcopy` away from the GPUI foreground thread. |
| `custom_provider.rs` | Owns the serial account / NewAPI / script-provider CRUD worker (including edit loads and save-time settings flush) and returns finished actions to the reducer. |
| `script_test.rs` | Owns the independent serial script Run Test worker and returns `ScriptProviderTestFinished` to the reducer. |
| `history.rs` | Owns the quota-history SQLite thread. It appends, loads, and purges jobs, then wakes the foreground with `QuotaHistoryLoaded`. It does not read settings or call the reducer. |
| `token_input.rs` | Drains token-display completion actions from the runtime ledger after a lightweight wake-up, then dispatches them in the GPUI foreground. Lookup I/O and request validity policy stay in runtime / application. |
| `linux_dbus.rs` | Linux-only D-Bus snapshot emission after foreground state changes. |

## Boundary

These modules may know GPUI foreground executors and shell-owned handles, but they should not own
domain policy. Refresh scheduling stays in `refresh/`; clipboard execution, custom-provider I/O,
and script test execution stay in their platform/runtime adapters; state changes still enter through
`AppAction`. Clipboard copies use a bounded queue and one dedicated worker, so queue submission is
non-blocking while the platform helper retains its stdin/write and process-exit deadlines. Script tests and CRUD use
independent queues/owners so a long test timeout cannot block save/delete/load. The CRUD queue is
persistent: shutdown closes only its enqueue side, then drains accepted jobs and joins its
worker within the shared 60 ms deadline; overdue workers detach, so unfinished transactions and
late results are not guaranteed to settle. Its worker writes each finished action to the reliable result ledger before
sending a lightweight foreground wake-up; if the foreground pump has stopped, quit settlement still
reduces the ledger. Refresh receives a Shutdown request and script-test uses out-of-band cancellation; both share
the bounded 60 ms join deadline with CRUD. The history queue is also persistent: shutdown closes
its enqueue side and joins within that same deadline. Loaded chart results still sitting in its
ledger are dropped instead of reduced into the quitting session.
