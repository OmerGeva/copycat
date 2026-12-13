<img src="src-tauri/icons/128x128@2x.png" alt="" width="96">

# Copycat

A keyboard-first clipboard history and screenshot tool for macOS. Press **⇧⌘V**, pick something you copied, and it pastes into the app you were already typing in. Press **⇧⌘4** to take a screenshot, mark it up, pin it or drag it where it is needed.

![The Copycat menu beside the pointer, with the full text of the selected copy](docs/screenshots/menu.png)

## Features

### It stays out of your way

The menu opens beside the pointer and follows it, and never covers it. It takes the keyboard without becoming the active app, so the field you were typing in keeps its place. Type to filter, or press ⌘1 to ⌘9 to paste straight away.

### See it before you paste it

Links show their site first, code and commands use a monospaced font, colours get a swatch, and images are shown whole.

![An image in the history with its preview](docs/screenshots/images.png)

![A copied colour with a large swatch](docs/screenshots/colours.png)

### Group by app

⌘G groups your copies by the app they came from, most recent app first.

![Copies grouped by app](docs/screenshots/by-app.png)

### Search one app

Type `@` to choose an app, then keep typing to search inside it.

![Choosing an app with @](docs/screenshots/app-filter.png)

![Searching within Google Chrome](docs/screenshots/app-search.png)

### Screenshots

⇧⌘4 opens a capture bar over your screen at once. Pick **Area**, **Window**, **Screen** or **Text** (space switches between Area and Window). Drag an area and let go, with a magnifier for the exact pixel; click a window; or click for the whole screen. A thumbnail shows in the corner with **Copy**, **Edit** and a pin button, and you can drag it straight into Slack, Mail, Finder or any other app. The last 10 screenshots are kept, apart from your clipboard history.

- **Copy text from the screen.** ⇧⌘2 (or Text in the capture bar): drag over any text and it is on your clipboard and in your history. A QR code gives you what it holds. The reading is done on your Mac by macOS.
- **Pin.** A pinned screenshot floats above every window at its real size. Drag it to move it, drag an edge to resize it, press 1 to 9 to make it see-through, ⌘C to copy it, esc to close it.
- **Edit.** Arrows, boxes, lines, text, pencil, highlighter, numbered steps, pixelate, spotlight and crop. Every mark stays editable until you finish. A background sets the screenshot on a gradient with padding, rounded corners and a shadow. **Done** saves the changes into the screenshot, **Copy** copies the result, and ⌘S saves it to the Desktop.

⇧⌘4 replaces macOS's own area screenshot, which macOS keeps for itself until you switch it off: **System Settings → Keyboard → Keyboard Shortcuts… → Screenshots**, untick **Save picture of selected area as a file**. The first screenshot asks for **Screen Recording** permission; without it macOS lets Copycat see only the wallpaper.

### Library

⌘L in the menu, or **Library…** in the menu bar, opens a window with everything Copycat keeps: your clipboard history by kind, your screenshots, and your pins. Preferences there switch between light, dark and the system's appearance, show which version you have, and open the latest release on GitHub in your browser.

![The Library window with the clipboard history and one copy selected](docs/screenshots/library.png)

### Pins and shortcuts

Pinned copies stay at the top. They are not pushed out by new copies, and Clear History keeps them. Double-tap ⌘ to see every shortcut.

![The shortcut list at the bottom of the menu](docs/screenshots/shortcuts.png)

| Key | Action |
|---|---|
| ⇧⌘V | Open or close Copycat |
| ⇧⌘4 | Take a screenshot |
| ⇧⌘2 | Copy text from the screen |
| ⌘L | Open the Library |
| ↵ | Paste the selected copy |
| ⌘1 to ⌘9 | Paste that row |
| ↑ ↓ | Move; going past the end shows older copies |
| ⌥↑ ⌥↓ | Move a page |
| ⌘↑ ⌘↓ | Newest, oldest |
| ⌘G | Group by app |
| ⌘P | Pin or unpin |
| ⌘I | Show or hide details |
| ⌘⌫ | Delete |
| esc | Clear the search, then close |

## Privacy

- **History is saved encrypted.** Text, images and screenshots survive quitting and updates. They live in `~/Library/Application Support/io.github.omergeva.copycat/`, sealed with XChaCha20-Poly1305. The key is kept in your login Keychain, never in that folder. The folder is readable by your user only and left out of Time Machine. Deleting a copy, or Clear History, removes it from disk too.
- **Marked secrets are skipped.** Copycat ignores copies an app has marked as [concealed, transient or auto-generated](https://nspasteboard.org), and anything copied while 1Password, Bitwarden, Passwords or Keychain Access is in front. A secret copied from anywhere else is kept like any other text.
- **No network features.** Copycat has no accounts, update checks or analytics; Preferences only opens the releases page in your browser. Text in a screenshot is read on your Mac. It is not sandboxed, so an outbound firewall is a sensible backstop.
- **It keeps** 200 unpinned copies, of which up to 30 can be images, and the last 10 screenshots. Images over 40 MB are skipped.

## Download

Get `Copycat_<version>_aarch64.dmg` from the [latest release](https://github.com/OmerGeva/copycat/releases/latest). It runs on Macs with Apple silicon (M1 or later) and macOS 12 or later.

1. Open the DMG and drag Copycat to Applications.
2. Open Copycat. Because the app is not notarized by Apple, macOS stops it the first time with this message. Click **Done**, not Move to Trash.

   <img src="docs/screenshots/not-opened.png" alt="macOS: “Copycat” Not Opened. Apple could not verify “Copycat” is free of malware." width="309">

3. Open **System Settings → Privacy & Security** and scroll down to **Security**. Next to the line about Copycat, click **Open Anyway**, confirm with your password or Touch ID, then click **Open**. You only do this once per version.

   Or, in Terminal, remove the download mark that triggers the check:

   ```bash
   xattr -dr com.apple.quarantine /Applications/Copycat.app
   ```

4. Press ⇧⌘V and paste something. macOS asks for Accessibility permission, which Copycat needs to paste for you. Turn Copycat on in **System Settings → Privacy & Security → Accessibility**. Depending on your macOS version, it may instead be under **Privacy & Security → Device control and data access → Accessibility**, or on macOS 12 under **System Preferences → Security & Privacy → Privacy → Accessibility**. Not the sidebar's own Accessibility page: that one is for vision and hearing settings.

   This opens the right page on any version:

   ```bash
   open "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"
   ```

   If Copycat isn't in the list, add it with **+** from Applications.

**After an update**, macOS also asks whether the new version may use the key that encrypts your saved history. The question comes from macOS, not Copycat. Enter your Mac login password and choose **Always Allow**, and your history carries over. If you choose Deny, Copycat saves nothing and leaves your saved history as it is.

<img src="docs/screenshots/keychain.png" alt="macOS: Copycat wants to use your confidential information stored in “Copycat history” in your keychain." width="486">

The release page lists the DMG's SHA-256 checksum, so you can check your download with `shasum -a 256`.

## Install from source

You need macOS 12 or later, Rust, and the Tauri command-line tool. There are no npm packages.

```bash
cargo install tauri-cli --version "^2" --locked
```

```bash
./scripts/install.sh
```

The script builds Copycat, replaces `/Applications/Copycat.app`, and opens it. To paste for you, Copycat needs Accessibility permission, which macOS asks for the first time. Local builds are signed ad hoc, so after each rebuild macOS asks again for Accessibility, and once for Copycat's Keychain key; choose Always Allow.

### Signing

macOS remembers Accessibility and Screen Recording per signing identity. Builds signed ad hoc get a new identity every time, so those permissions reset with every rebuild. To avoid that, make a free self-signed certificate once:

```bash
./scripts/make-signing-cert.sh
```

`install.sh` then signs with it automatically. It does not remove the first-launch warning for downloads; only Apple's paid notarization does.

## Limits

- Copies of both text and an image keep the text.
- It does not start at login.
- Other apps cannot use ⇧⌘V while Copycat is running.

## About the screenshots

They are rendered by `scripts/screenshots/make.py` from the app's own interface code, with made-up copies. macOS draws the frosted background in the app; the pictures approximate it. App icons belong to their owners.

## License

MIT. See [LICENSE](LICENSE).
