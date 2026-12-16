# Reporting a security issue

Contact the maintainer privately at the address listed in the [workspace
manifest](Cargo.toml). Include the Vesta version, operating system, installation
source, affected workflow and minimal steps using synthetic data. Omit tokens,
private media, full logs and other people's information. Please coordinate
disclosure before posting details in a public issue.

## Release integrity

Download installers from [Vesta releases](https://github.com/vesta-learning/vesta/releases).
When supplied, compare the SHA-256 digest of the local installer with its entry
in `SHA256SUMS.txt`. For Windows or macOS ARM64 use the corresponding
`SHA256SUMS-windows-arm64.txt` or `SHA256SUMS-macos-arm64.txt`. Use
`sha256sum FILE` on Linux, `shasum -a 256 FILE` on macOS, or
`Get-FileHash FILE -Algorithm SHA256` in PowerShell. These checks detect
corruption. They do not authenticate the publisher independently of GitHub.

## Plugins

A plugin runs local code with the account's OS permissions. Review the source,
entry command, permissions and changes before installation or updates. Host
permissions govern Vesta APIs only. See the [plugin contract](docs/PLUGINS.md).
