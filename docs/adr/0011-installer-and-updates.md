# 0011. The installer and updates

Accepted, 2026-12-11.

## Decision

A release has three files: the portable zip, `litebrisk-llm-<version>-setup.exe` and the
signed update manifest. The setup installs the app for the current user; the app updates
itself in place, from GitHub Releases, only when the user has turned update checks on, and
only with files whose hashes a key of ours has signed.

### Release files

| File | What it is |
|---|---|
| `litebrisk-llm-<version>-windows-x64.zip` | The app: `litebrisk-llm.exe`, README, licenses, notices and a `portable` marker, in one top folder |
| `litebrisk-llm-<version>-setup.exe` | The setup program with that zip appended to it |
| `litebrisk-llm-windows-x64.update.json` | The signed manifest of the zip, under the same name in every release |
| `SHA256SUMS` | For people who check by hand |

`cargo xtask dist` builds all four into `dist\`. Signing the manifest needs the key file
named by `LITEBRISK_LLM_UPDATE_KEY_FILE`; without it `dist` builds the rest and says the
release cannot update installed copies.

### The setup

One executable, `crates/setup`, a small GPUI window in the product's colors. With a zip
appended it installs; without one, copied into the install folder as `uninstall.exe`, it
uninstalls (`--modify` changes the shortcuts). `--silent` does either without a window.

- Per user, no administrator rights: files in `%LOCALAPPDATA%\Programs\Litebrisk LLM`,
  registration under `HKCU` (Apps & features with Modify and Uninstall, App Paths),
  shortcuts in Start and, if asked, on the Desktop. Nothing else: no PATH entry, no file
  types, no Explorer menu, no service, no scheduled task.
- The zip is unpacked through a staging folder and swapped in file by file; a failure puts
  back what was swapped. The `portable` marker is not installed, so an installed copy uses
  the data folder of ADR 0005.
- Installing over an existing install is an update: the files are replaced, the data
  folder is not touched.
- The setup waits while `litebrisk-llm.exe` runs from the install folder, and says so.
- Uninstalling removes what the setup installed and registered and nothing else: files the
  user put in the folder stay, and the data folder (models, chats, settings) stays. The last
  page says where it is and how big it is, so the user can delete it.
- The setup is not code-signed until a certificate exists; SmartScreen will warn. The
  release notes say how to check `SHA256SUMS`.

### Updates in the app

Settings > General has **Check for updates**, off by default (the family standard), and
**Check now**. Neither runs while Work offline is on.

- With the switch on, the app checks once at start when the last check is a day old. There
  is no timer: an app left open for a week checks at its next start or when the user asks.
- The check is one request through `net` (ADR 0007): `GET
  https://github.com/thirisnospoon/litebrisk-llm/releases/latest/download/litebrisk-llm-windows-x64.update.json`,
  answer capped at 1 MB. The redirect goes to `release-assets.githubusercontent.com`, which
  ADR 0007 already allows. No GitHub API, no new host, nothing about the user is sent
  beyond what any HTTPS request carries.
- The manifest is verified before a byte of it is parsed. It says the version, the release
  notes, the zip's name, size and SHA-256, and every file in the zip with its size and
  SHA-256. A newer version shows in the status bar with Details; the user can skip it.
- **Update** downloads the zip through `net` as a pinned download (size and SHA-256 from the
  manifest), unpacks it into a staging folder next to the install, checks that the files
  are exactly the manifest's, then swaps them in. A running exe cannot be overwritten on
  Windows, but it can be renamed: each replaced file becomes `<name>.old`, deleted at the
  next start. **Restart** starts the new exe, which waits for the old process to end before
  it takes the data folder lock.
- Only an installed copy or a portable one (the `portable` marker) updates in place; a build
  from source gets a link to the release page.

### The signature

An ed25519 key, used for nothing else. The manifest is JSON `{ signed, key, signature }`;
the signature covers `litebrisk-llm-update-manifest-v1\n` followed by the bytes of `signed`,
so nothing needs canonical JSON and nothing is parsed before it is verified. The public key
is compiled into the app (`update::PUBLIC_KEYS`, a list so the key can be rotated); the
secret key is a file outside the repository. `cargo xtask update-key new <file>` makes one
and prints the public key.

An update installs only when all of these hold:

- the signature verifies with a compiled-in key;
- the manifest's product is `litebrisk-llm`, its platform `windows-x64`, its format 1;
- its version is newer than the running one (no downgrade, no replay of an old release);
- the zip matches its size and SHA-256;
- the unpacked files are exactly its list, each with its size and SHA-256, all inside the
  staging folder.

Anything else stops the update before a file is swapped, with the reason and the release
page.

## Alternatives rejected

- **MSI or MSIX.** MSI needs the WiX toolchain and per-machine thinking; MSIX needs a
  signing certificate before it installs at all. The setup is 200 lines of logic around
  files and `HKCU`.
- **Inno Setup or NSIS.** A second language and toolchain in the build, and the installer
  would not look like the family.
- **GitHub's asset digests as the trust.** Whoever can edit a release can also edit its
  digests. Our own key moves the trust to a file that never touches GitHub.
- **The GitHub API for the latest release.** A new host, a rate limit, and JSON we would
  parse before checking anything. The fixed asset name gives the same answer with one
  request to a host the app already uses.
- **Checking on a timer.** The app does nothing while idle; a check at start is enough.
- **Updating silently.** The family standard forbids it, and a person should know when the
  program they run changes.

## Failure modes

| What happens | What the user sees |
|---|---|
| No network, Work offline, GitHub down | The check fails quietly at start; Check now says why |
| A release without a manifest, or signed with another key | "This update cannot be verified", with the release page |
| The download stops | The partial file stays and Update resumes it |
| The zip or a file in it does not match | Nothing is swapped; the staging folder is deleted |
| A file cannot be replaced (antivirus, a lock) | The files swapped so far are put back |
| The app crashes mid-swap | The next start finishes nothing and rolls nothing back by guess: the `.old` files stay until a clean start removes them, and the setup repairs the install |
| Two copies update at once | A lock file in the install folder; the second says another update is running |
| The secret key leaks | A key rotation: a release adds a new key and drops the old one |
| The secret key is lost | Installed copies cannot verify new releases; the setup still installs them, and a release that adds a new key restores updates |

## Threat model

- **Someone who can edit the GitHub release** can replace the zip, the setup and the digests.
  Installed copies refuse the zip (the signature); new installs from a replaced setup are not
  protected until the setup is code-signed.
- **A network attacker** sees HTTPS to GitHub; certificate checks are Windows'. A modified
  manifest fails the signature; a modified zip fails the hash.
- **The zip itself** is hostile input even when signed: entry count, total size and every
  path are bounded and checked against the manifest before anything moves.
- **Other users of the computer** cannot write to the per-user install folder.
- **A program running as the user** can already replace the exe; updates do not change that.
