# EniTimer for Apple Watch

Watch-only app written in Swift and SwiftUI, independent from the Rust desktop
app at the repository root. No third-party dependencies.

## Commands

Run from the repository root.

```bash
xcodebuild test -project watch/EniTimerWatch.xcodeproj -scheme EniTimerWatch \
  -destination 'platform=watchOS Simulator,name=Apple Watch Ultra 2 (49mm)'
xcodebuild build -project watch/EniTimerWatch.xcodeproj -scheme EniTimerWatch \
  -destination 'generic/platform=watchOS'
```

The watch tests do not run in CI.

## Conventions

- The user interface is in Spanish (Spain). Code, comments and docs are in
  English.
- The project uses synchronised folders: a file added under `EniTimerWatch/` or
  `EniTimerWatchTests/` belongs to its target without editing the project file.
- Tests use Swift Testing.

## Testing on the watch

Double Tap only works on a real watch (Series 9, Ultra 2 or later). Install
from Xcode, then stop the run and open the app from the watch: the debugger
changes how the system launches and suspends it.
