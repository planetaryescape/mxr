# mxr for iOS

The native iOS client connects to your `mxr` server over HTTPS and Server-Sent Events (SSE). It caches mail locally in SQLite with FTS5 search, queues offline actions until the server returns, shares content into Compose from other apps, and receives incoming-mail alerts over Apple Push Notifications (APNs).

## Requirements

- macOS with Xcode 26 or later (deployment target iOS 26.0, Swift 6 strict concurrency)
- `xcodegen` (`brew install xcodegen`)
- A running `mxr` remote gateway (`mxr serve`) and either an access key (`mxr serve key create`) or an approved pairing (`mxr serve pair approve`)

## Generate and run locally

1. Change to `clients/ios` and generate `Mxr.xcodeproj`:

```bash
cd clients/ios
xcodegen generate
```

2. Build the app for an iOS simulator:

```bash
xcodebuild -project Mxr.xcodeproj -scheme Mxr -destination 'platform=iOS Simulator,name=iPhone 18 Pro' -jobs 5 build
```

3. Launch the app. Enter your `mxr` server URL and paste an access key (`client_id:64-hex-secret`), request pairing from the phone and approve it on your host, or tap `Try with sample mail` to explore without a server.

## Run unit and UI tests

Use a dedicated simulator. The UI tests clear the app’s saved credentials on that simulator and open fictional mail. Replace `iPhone 18 Pro` with the name of an installed simulator if needed.

```bash
xcodebuild test -project Mxr.xcodeproj -scheme Mxr \
  -destination 'platform=iOS Simulator,name=iPhone 18 Pro' \
  -jobs 5 -parallel-testing-enabled NO \
  CODE_SIGN_IDENTITY=- CODE_SIGN_STYLE=Manual DEVELOPMENT_TEAM= \
  PROVISIONING_PROFILE_SPECIFIER= SWIFT_TREAT_WARNINGS_AS_ERRORS=YES
```

Add `-only-testing:MxrTests` for unit tests or `-only-testing:MxrUITests` for the on-screen journeys. The optional gateway test needs `TEST_RUNNER_MXR_LIVE_SERVER_URL` and `TEST_RUNNER_MXR_LIVE_ACCESS_TOKEN` in the environment. Use a test mailbox because the journey captures screenshots.

## Try the inbox without a server

Choose **Try with sample mail** on the welcome screen. The sample inbox uses fictional messages. It sends no email.

1. Open Pat Colleague under **Your turn**. Type a reply, then expand it. Check that the composer keeps your text.
2. Tap **To** to edit recipients. Use **Next** to move through the visible fields. Close the composer to keep the draft.
3. Open **Search** and choose **Invoices this year**. The results include invoice 2847.
4. Use **Boxes** between Search and Compose to switch lists.
5. Tap **Edit** in Boxes. Choose **By date** to open the newest conversations first. Turn off **Show mail modes** to hide the tiles, or choose **Put Inbox first** to keep the tiles and move Inbox to the top.
6. In the date view, tap the star beside a preview. Check that the conversation stays in place. Tap the name to open the conversation and go back to see the unread dot clear. Tap the initials to select it without opening it.

## Share into Compose and attach files

The app embeds `MxrShareExtension` (`xyz.planetaryescape.Mxr.ShareExtension`), sharing App Group `group.xyz.planetaryescape.Mxr` (`Config/Mxr.entitlements` and `Config/MxrShareExtension.entitlements`).

When you share text, URLs, photos, videos, PDFs, or files from another iOS app into mxr, `ShareViewController` writes a staged manifest and copied files into the App Group container (`Sources/Shared/SharedComposeHandoff.swift`) and opens the main app at `mxr://share/<id>`. Inside Compose, the Attach menu offers `Choose files`, `Photo & video library`, and `Take photo`, uploading each attachment in three SHA-256 verified steps.

## Push notifications

The iOS app enables APNs in `Config/Mxr.entitlements` (declared as `development` for local debug builds, which register with `sandbox: true` in `NotificationManager.swift`; App Store and TestFlight distribution exports sign with the `production` APNs environment) and falls back to `BGAppRefreshTask` (`xyz.planetaryescape.Mxr.refresh`) when notifications are enabled in Settings.

To enable instant APNs delivery from `mxr serve`, set these environment variables on the host running the gateway:

- `MXR_APNS_KEY_PATH`: Path to your Apple APNs `.p8` private key file (`0600`).
- `MXR_APNS_KEY_ID`: Your 10-character APNs Key ID.
- `MXR_APNS_TEAM_ID`: Your 10-character Apple Developer Team ID.
- `MXR_APNS_TOPIC`: Optional bundle identifier override. Defaults to the bundle ID registered by each phone.
- `MXR_APNS_DEVICES_PATH`: Optional path for the persisted device-token JSON file (`0600`). Defaults to `remote-push-devices.json` beside the daemon socket.

The remote gateway exposes `POST /api/v1/remote/push/register`, `DELETE /api/v1/remote/push/register`, and `GET`/`POST /api/v1/remote/push/preferences` (authenticated with the client's native bearer token) and dispatches APNs notifications per device preference (`core/web/src/remote_push.rs`). New and legacy devices default to people, to-dos, and important mail, keeping sign-in codes, updates, reading, and other mail off until enabled in Settings.

## Ship to TestFlight

Before the first upload, register both bundle IDs (`xyz.planetaryescape.Mxr` with Push Notifications and App Groups, and `xyz.planetaryescape.Mxr.ShareExtension` with App Groups) and create the App record once in App Store Connect. Apple does not expose App record creation over the App Store Connect API.

Sign in to Xcode (Settings › Accounts) with an Apple account on the team before you release. The App Store Connect API key handles bundle ID registration, build polling, and beta release notes, while the export step signs with Xcode's account because the API key cannot use cloud-managed distribution certificates.

Run the release script from the repository root with specific tester notes:

```bash
ASC_KEY_ID=<key-id> \
ASC_ISSUER_ID=<issuer-id> \
ASC_KEY_PATH=/path/to/AuthKey_<key-id>.p8 \
node clients/ios/scripts/release.mjs "Short beta release notes for testers."
```

The script refuses empty notes and notes that say "bug fixes and improvements". It also stops if the checkout has uncommitted or untracked changes, so the build matches a commit. It ignores the generated `Mxr.xcodeproj`, `Config/Info.plist` and `.build/`. It then:

1. Registers the bundle ID if it is missing and runs `xcodegen generate`.
2. Archives with the build number set to the current UTC time (`YYYYMMDDHHMM`, for example `202612201607`). `MARKETING_VERSION` in `project.yml` matches the mxr `0.6.x` release version and updates automatically through Release Please.
3. Exports and uploads the build for internal testing only.
4. Waits up to 60 minutes for App Store Connect to mark the build `VALID`.
5. Writes your notes as the build's "What to Test" text (`en-GB`), and adds a last line such as `Built from commit 22fb1b137.`
6. Adds the build to the `Personal` internal group, and creates that group if it is missing.

When `agent-work` is on `PATH`, the archive and export run through its build queue. Do not wrap the script in `agent-work run`. Time spent waiting in the queue counts toward any timeout around the command.

| Variable | Default | Use |
|---|---|---|
| `MXR_TESTFLIGHT_GROUP` | `Personal` | Internal group that gets the build |
| `MXR_APP_STORE_ELIGIBLE=1` | unset | Export a build that can also go to external testers and the App Store |
| `MXR_ARCHIVE_ONLY=1` | unset | Build the signed archive and stop before upload |
| `MXR_BUILD_WRAPPER` | `agent-work run --` when found | Command that runs `xcodebuild`. Set `none` to run it directly |
| `MXR_DEVELOPMENT_TEAM` | `ASC_TEAM_ID`, else `WAVMJLFY95` | Signing team |

release-please updates `MARKETING_VERSION` in `project.yml`, but it does not build or upload the iPhone app. A merge to `main` and a tagged mxr release leave TestFlight unchanged until someone runs this script.

If you already built a signed archive and only want to upload it, set `RELEASE_STAMP=<timestamp>` and still pass the required tester notes argument. The script reads the commit it saved next to that archive (`.build/release/Mxr-ios-<timestamp>.commit`). It stops if the file is missing.

```bash
RELEASE_STAMP=<timestamp> \
ASC_KEY_ID=<key-id> \
ASC_ISSUER_ID=<issuer-id> \
ASC_KEY_PATH=/path/to/AuthKey_<key-id>.p8 \
node clients/ios/scripts/release.mjs "Short beta release notes for testers."
```

When archiving and exporting on a remote Mac over SSH:

- Run `xcodebuild archive` and `xcodebuild -exportArchive` inside the logged-in Aqua GUI session (for example via a LaunchAgent runner); raw SSH fails `codesign` with `errSecInternalComponent` when the login keychain is locked.
- Put `/usr/bin` ahead of Homebrew in `PATH` (`PATH=/usr/bin:/bin:/usr/sbin:/sbin`) during `-exportArchive`, because Homebrew's `rsync` rejects macOS `rsync`'s `-E` (`--extended-attributes`) flag and aborts export with `Copy failed`.

## Architecture

- `Sources/Shared/`: App Group share-handoff staging (`SharedComposeHandoff.swift`) compiled into both `Mxr` and `MxrShareExtension`.
- `ShareExtension/`: iOS Share Extension (`ShareViewController.swift` and `Info.plist`).
- `Config/`: App and extension entitlements (`Mxr.entitlements`, `MxrShareExtension.entitlements`) and generated `Info.plist`.
- `Sources/MXCore/`: Keychain storage, typed API client (`MxrAPIClient`, backed by `MxrCore` and `MxrHTTP` from [`sdks/swift`](../../sdks/swift/README.md) so no IPC code links into iOS), SSE event stream (`MxrSSEClient`), SQLite WAL and FTS5 cache, outbox queue, HTML email canvas with tracker blocking, and bundled sample data.
- `Sources/MXDesign/`: Four themes (Dark, Light, Eclipse, Paper), a type factory using the system font for every role, directional two-stage swipe rows, Core Haptics, Low Tide canvas, and shared controls.
- `Sources/MXApp/`: Root app entry, `mxr://` and `mailto:` URL handling, background refresh, push registration, the single-stack shell with its bottom bar (Search, Boxes, Compose), and optimistic state store.
- `Sources/MXFeatures/`: Onboarding, Inbox home, Boxes sheet, Screener, People, Person page, To do, Updates, Arrivals, Reading, Newsletter reader, Archive, Mailbox lists, Thread reader, Compose, Search, Rules, Ask, Owed, Focus, Deliveries, Promises, Activity, Analytics, Subscriptions, and Settings.
- [DESIGN_SPEC.md](DESIGN_SPEC.md): Full visual and interaction specification for iOS.
