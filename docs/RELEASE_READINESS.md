# Public release checklist

Use this checklist alongside [installer testing](SETUP_TESTING.md). Record the tag,
commit, OS, architecture and asset hash with each result. A successful build alone
does not exercise the installed application.

## 1. Installers

The main release requires fresh-runner Ubuntu 24.04 DEB and Windows x64 NSIS
install, launch and removal checks. Numeric releases also test MSI. ARM64 is
published separately after the main assets. Check its Windows installation and
macOS DMG job separately before promotion. The macOS job copies the app from a
read-only image before testing architecture, signatures and startup.

For each OS, manually launch the GUI from the installed location, open media,
transcribe a short clip, save and reopen subtitles, check the CLI, upgrade from
the preceding version and uninstall. Also test RPM, Arch and Flatpak on their
target distributions. Hosted runners have preinstalled tooling.

## 2. Source, license and history review

- Distribution notices live in [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md).
  The 55 desktop SVG flags come from the pinned 4x3 flag-icons set listed there.
  Review provider logos, application icons, fonts, bundled native libraries,
  model terms and brand permissions before announcing broad distribution.
- Preserve evidence of permission for each movie transfer and translated subtitle
  in Test_Subs, including historical copies. A download URL is insufficient.
  The downloadable Whisper benchmark now uses original sentences, espeak-ng and
  FFmpeg. Old filenames support existing launchers. Historical fixtures and
  previously published archives are unaffected.
- Fetch all authorized branches and tags into a full clone. Run
  `gitleaks git --log-opts='--all --full-history' --redact=100` and scan a clean
  export with `gitleaks dir --redact=100 PATH`. Keep reports private. Review each
  match before dismissing it, including shortcuts, API key test data and contract
  hashes. Rotate any confirmed credentials before considering history changes.

## 3. RustSec

Run `python3 build-scripts/audit_rust.py` with cargo-audit installed. CI fails on
vulnerabilities and unreviewed warning IDs. Known warnings remain visible.
Recheck reverse dependencies with `cargo tree -i PACKAGE` on each update and
remove obsolete entries from REVIEWED.

- chrono remains through rmcp and schemars. The GUI uses time directly. Support
  log filenames now use UTC.
- proc-macro-error and glib 0.18 belong to the GTK desktop stack. Avoid
  VariantStrIter and review [RUSTSEC-2024-0429](https://rustsec.org/advisories/RUSTSEC-2024-0429.html)
  when updating GTK. Check transitive use as well as application code.
- zbus_names, zvariant and zvariant_derive require upstream migration in the
  D-Bus stack. Newer compatible versions still produced warnings during review.

## 4. Signing

Use trusted release tags, protected workflow refs and ephemeral hosted runners.
Keep private keys out of Git and logs. Configure GitHub Actions secrets first,
then enable the corresponding repository variable with the string `true`.
Preview dispatches receive no signing credentials. Disabled signing preserves
unsigned Windows and ad-hoc macOS builds. Enabled signing fails on missing inputs.

- `VESTA_SIGN_WINDOWS` requires `WINDOWS_CERTIFICATE` (base64 PFX containing
  one exportable code-signing identity) and `WINDOWS_CERTIFICATE_PASSWORD`.
  Hardware-backed or cloud-only keys require a separate provider integration.
  Check Authenticode and timestamps on both installed executables and installers.
- `VESTA_SIGN_MACOS` requires `APPLE_CERTIFICATE` (base64 Developer ID Application
  P12), `APPLE_CERTIFICATE_PASSWORD`, `APPLE_SIGNING_IDENTITY`, `APPLE_ID`,
  `APPLE_PASSWORD` (app-specific) and `APPLE_TEAM_ID`. Tauri signs and notarizes
  the app. The workflow submits and staples the DMG and verifies the copied app
  with Gatekeeper. Check an actual browser download with quarantine enabled.

## 5. Software bill of materials

Run `python3 build-scripts/generate_sbom.py release/vesta.cdx.json` with Python
3.11+ and Cargo. The release includes this CycloneDX 1.6 inventory in SHA256SUMS.txt.
It covers Cargo workspace resolution and the desktop npm lock, including optional,
development, vendored and cross-platform packages. License names reflect package
metadata. Verify the notices separately. This source inventory excludes system
packages, toolchains, runtime downloads, embedded C/C++ subprojects without their
own Cargo entry and external plugins. It cannot establish exact binary composition.
