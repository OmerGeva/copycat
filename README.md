<p align="center">
  <img src="src-tauri/icons/128x128@2x.png" alt="" width="112">
</p>

<h1 align="center">Copycat</h1>

<p align="center">
  Everything you copy, one keystroke away.<br>
  A free, open-source clipboard history and screenshot tool for macOS.
</p>

<p align="center">
  <a href="https://omergeva.github.io/copycat/"><b>Website</b></a> ·
  <a href="https://github.com/OmerGeva/copycat/releases/latest"><b>Download for Mac</b></a> ·
  <a href="#install-from-source">Build from source</a>
</p>

![The Copycat menu beside the pointer, with the full text of the selected copy](docs/screenshots/menu.png)

Press **⇧⌘V**, pick something you copied, and it pastes right where you were typing. Press **⇧⌘4** to take a screenshot, then mark it up, pin it or drag it where it is needed. The [website](https://omergeva.github.io/copycat/) walks through all of it.

## What it does

- **Clipboard history that stays out of your way.** The menu opens beside the pointer and never takes focus from the field you were typing in. Type to filter, `@` to search one app, ⌘G to group by app, ⌘1 to ⌘9 to paste straight away.
- **See it before you paste it.** Links show their site, code keeps its shape, colours get a swatch and images are shown whole.
- **Screenshots.** ⇧⌘4 opens a capture bar: area (with a magnifier), window or whole screen. The corner thumbnail can be copied, edited, pinned or dragged into Slack, Mail, Finder or any other app. They are kept apart from your clipboard history, for 30 days or as long as you choose in Preferences.
- **Copy text from the screen.** ⇧⌘2: drag over any text, or a QR code, and it is on your clipboard. macOS reads it on your Mac.
- **Pin.** A pinned screenshot floats above every window. Drag to move, drag an edge to resize, 1 to 9 to make it see-through.
- **Edit.** Arrows, boxes, text, highlighter, numbered steps, pixelate, spotlight, crop, and a background for sharing. Every mark stays editable until you finish.
- **Library.** ⌘L opens one window with your history by kind, your screenshots and your pins, plus Preferences.

![The Library window with the clipboard history and one copy selected](docs/screenshots/library.png)

### Shortcuts

Double-tap ⌘ in the menu to see them all.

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

⇧⌘4 replaces macOS's own area screenshot, which macOS keeps for itself until you switch it off: **System Settings → Keyboard → Keyboard Shortcuts… → Screenshots**, untick **Save picture of selected area as a file**.

Or switch it off from Terminal. The second line applies it without logging out:

```bash
defaults write com.apple.symbolichotkeys AppleSymbolicHotKeys -dict-add 30 '<dict><key>enabled</key><false/><key>value</key><dict><key>parameters</key><array><integer>52</integer><integer>21</integer><integer>1179648</integer></array><key>type</key><string>standard</string></dict></dict>'
/System/Library/PrivateFrameworks/SystemAdministration.framework/Resources/activateSettings -u
```

To give ⇧⌘4 back to macOS, run the same two lines with `<true/>` in place of `<false/>`.

## Privacy

- **History is saved encrypted.** Text, images and screenshots survive quitting and updates. They live in `~/Library/Application Support/io.github.omergeva.copycat/`, sealed with XChaCha20-Poly1305. The key is kept in your login Keychain, never in that folder. The folder is readable by your user only and left out of Time Machine. Deleting a copy, or Clear History, removes it from disk too.
- **Marked secrets are skipped.** Copycat ignores copies an app has marked as [concealed, transient or auto-generated](https://nspasteboard.org), and anything copied while 1Password, Bitwarden, Passwords or Keychain Access is in front. A secret copied from anywhere else is kept like any other text.
- **No network features.** Copycat has no accounts, update checks or analytics; Preferences only opens the releases page in your browser. Text in a screenshot is read on your Mac. It is not sandboxed, so an outbound firewall is a sensible backstop.
- **It keeps** 200 unpinned copies, of which up to 30 can be images. Images over 40 MB are skipped. Screenshots are kept for 30 days, or 1 day, 1 week, 1 year or forever as set in Preferences, which also shows the space they take. Lock a screenshot in the Library and it is never deleted automatically.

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

The script builds Copycat, replaces `/Applications/Copycat.app`, and opens it. To paste for you, Copycat needs Accessibility permission, which macOS asks for the first time. Make the signing certificate below first, or macOS asks again for Accessibility and Screen Recording after every rebuild.

### Signing

macOS remembers Accessibility and Screen Recording per signing identity. Builds signed ad hoc get a new identity every time, so those permissions reset with every rebuild. To avoid that, make a free self-signed certificate once:

```bash
./scripts/make-signing-cert.sh
```

`install.sh` then signs with it automatically, and new builds keep Accessibility and Screen Recording. macOS still asks once per build for Copycat's Keychain key; choose Always Allow. The certificate does not remove the first-launch warning for downloads; only Apple's paid notarization does.

## Limits

- Copies of both text and an image keep the text.
- It does not start at login.
- Other apps cannot use ⇧⌘V while Copycat is running.

## About the screenshots

The pictures here are rendered by `scripts/screenshots/make.py` from the app's own interface code, with made-up copies. macOS draws the frosted background in the app; the pictures approximate it. App icons belong to their owners.

## License

MIT. See [LICENSE](LICENSE).
