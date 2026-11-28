# Delta Specification: headless-session-hygiene

## MODIFIED Requirements

### Requirement: Media daemons run quiet
With media on, the helper SHALL run WirePlumber with `policy`, load no `libpipewire-module-rt`, and use helper-private config, state, and data homes without touching user WirePlumber state. Any temporary client config fragments written during session setup MUST be removed on teardown, and crashed media daemons MUST fail hygiene rather than reading empty `/proc/<pid>/maps`.

#### Scenario: Screen capture still works
- **WHEN** a lane captures a frame through mutter's ScreenCast and `pipewiresrc` in a `screencast` session
- **THEN** the frame is captured as before, which was measured at 640x480 with one buffer
- **AND** no thread of the session runs at SCHED_RR or SCHED_FIFO, and no process raised its priority

#### Scenario: Host devices stay untouched
- **WHEN** a `screencast` session's services are running
- **THEN** `pw-dump` lists no object whose `device.api` is `alsa`, `v4l2`, `libcamera` or `bluez5`
- **AND** `~/.local/state/wireplumber` is not opened by any session process

#### Scenario: Client configuration needs a private config home
- **WHEN** media are on and the session's `XDG_CONFIG_HOME` is unset or inside the real home's XDG trees
- **THEN** the helper refuses to start and prints a bounded diagnostic

#### Scenario: Session teardown cleans fragments and detects crashed daemons
- **WHEN** a session with media finishes normally
- **THEN** `50-gtk-lush-session-quiet.conf` written by `write_fragments` is removed and any unexpectedly exited PipeWire/WirePlumber child fails the session

### Requirement: No accessibility bus or portals unless the profile asks
In a profile with a11y off, the helper SHALL set `GTK_A11Y=test` and `NO_AT_BRIDGE=1` (allowing caller `GTK_A11Y=none`) before the session bus starts; with portals off it SHALL set `ADW_DISABLE_PORTAL=1`. Overriding a recommended-environment profile with `--portals on` MUST clear any `GDK_DEBUG=no-portals` injected by the base profile.

#### Scenario: A widget session runs the suite
- **WHEN** the widget suite runs in a `widget` session
- **THEN** no `org.a11y.Bus`, `org.freedesktop.portal.Desktop` or `org.freedesktop.portal.Documents` name was acquired on the session bus at any point of the session, which the guard reads from a `NameOwnerChanged` record and not only from the names left at teardown
- **AND** `gtk4::test_accessible_has_property`, `has_state` and `has_relation` still observe the state the tests set

#### Scenario: The accessibility smoke runs
- **WHEN** `make accessibility-smoke` runs in an `accessibility` session
- **THEN** AT-SPI is available to the app and the lane's assertions pass as before

#### Scenario: Enabling portals overrides base GDK_DEBUG=no-portals
- **WHEN** a session starts with `--profile widget --portals on`
- **THEN** `GDK_DEBUG=no-portals` is removed from the launched session environment unless explicitly supplied by the caller

### Requirement: Runtime guard fails a dirty session
At teardown, before stopping services, the helper SHALL evaluate observations without holding `Mutex<Collected>` across synchronous `gdbus` subprocesses, and SHALL stop monitors before stopping the private system bus. Violations MUST fail with `SESSION-HYGIENE: <class>: <detail>`, and `Plan` encoding MUST preserve empty `""` target arguments.

#### Scenario: The bare configuration is caught
- **WHEN** the helper runs a `screencast` session with the previous configuration: no profile and no fragments, so module-rt loads, with a scratch state home that is never the user's
- **THEN** the run fails with the `rtkit`, `bluez`, `hardware-device` and `module-rt` classes
- **AND** the quiet configuration in the same scenario passes

#### Scenario: A toolkit update reactivates the accessibility bus
- **WHEN** a GTK, Libadwaita or portal update makes a session with a11y off activate `org.a11y.Bus`
- **THEN** that run fails with `SESSION-HYGIENE: accessibility-bus` and names the activated service

#### Scenario: Lanes report the class
- **WHEN** a lane's session fails the guard
- **THEN** the lane's manifest records `failure_status: session-hygiene`, and its runner prints the `SESSION-HYGIENE:` line

#### Scenario: Empty target arguments survive inner-stage Plan encoding
- **WHEN** a caller passes an empty string `""` argument to `gtk-lush-session`
- **THEN** `Plan::encode` / `Plan::decode` preserves the empty argument and stops monitors before stopping the system bus
