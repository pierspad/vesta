#!/usr/bin/env python3
"""Guard release publishing against cancellation, partial builds, and tag mismatch."""
from pathlib import Path
import json
import os
import subprocess
import tempfile
import textwrap

ROOT = Path(__file__).resolve().parents[1]


def require(condition, message):
    if not condition:
        raise AssertionError(message)


def run_block(text, step_name):
    """Extract an indented shell run block; execute it as bash in a fixture."""
    lines = text.splitlines()
    start = next(i for i, line in enumerate(lines) if line.strip() == f'- name: {step_name}')
    run = next(i for i in range(start + 1, len(lines)) if lines[i].strip() == 'run: |')
    indent = len(lines[run]) - len(lines[run].lstrip())
    end = run + 1
    while end < len(lines) and (not lines[end].strip() or len(lines[end]) - len(lines[end].lstrip()) > indent):
        end += 1
    return textwrap.dedent('\n'.join(lines[run + 1:end]))


def check_shell_behavior(build, arm64):
    tag_check = run_block(build, 'Verify release tag matches source version')
    arm64_tag_check = run_block(arm64, 'Verify release tag matches source version')
    fallback = run_block(build, 'Prepare fallback release body')
    collect = run_block(build, 'Prepare release files')
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        (root / 'build-scripts').mkdir()
        (root / 'build-scripts/PKGBUILD').write_text('pkgver=0.29.1\n', encoding='utf-8')
        subprocess.run(['git', 'init', '-q', directory], check=True)
        subprocess.run(['git', '-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.invalid',
                        'commit', '--allow-empty', '-qm', 'test fixture'], cwd=root, check=True)
        artifacts = root / 'artifacts'
        for name in ('vesta_0.29.1_amd64.deb', 'vesta-0.29.1-1.x86_64.rpm', 'vesta_x64-setup.exe', 'vesta.flatpak'):
            package = artifacts / name
            package.mkdir(parents=True)
            (package / name).touch()
        subprocess.run(['bash', '-c', collect], cwd=root, check=True, capture_output=True)
        require({path.name for path in (root / 'release').iterdir()} ==
                {path.name for path in artifacts.iterdir()} | {'SHA256SUMS.txt'},
                'release must collect Linux, Windows, Arch, and Flatpak installers')

        subprocess.run(['sha256sum', '-c', 'SHA256SUMS.txt'], cwd=root / 'release',
                       check=True, capture_output=True)
        for platform in ('windows', 'macos'):
            require(f'SHA256SUMS-{platform}-arm64.txt' in arm64, 'missing ARM checksum list')

        env = {**os.environ, 'GITHUB_REPOSITORY': 'vesta-learning/vesta'}
        for tag, succeeds in [('v0.29.1', True), ('v0.29.0', False)]:
            for script, label in [(tag_check, 'build.yml'), (arm64_tag_check, 'build-arm64.yml')]:
                result = subprocess.run(['bash', '-c', script], cwd=root, env={**env, 'RELEASE_TAG': tag}, capture_output=True)
                require((result.returncode == 0) == succeeds, f'tag validation behavior in {label} is incorrect for {tag}')
        # Tags are data: fallback generation must never interpret shell syntax.
        tag = 'v0.29.1$(touch unexpected-file)'
        subprocess.run(['bash', '-c', fallback], cwd=root, env={**env, 'RELEASE_TAG': tag}, check=True)
        body = (root / 'release-notes-for-tag.md').read_text(encoding='utf-8')
        sha = subprocess.check_output(['git', 'rev-parse', 'HEAD'], cwd=root, text=True).strip()
        require(tag in body and f'https://github.com/vesta-learning/vesta/commit/{sha}' in body,
                'fallback must contain the literal tag and the checked-out source commit')
        require(not (root / 'unexpected-file').exists(), 'fallback interpreted the tag as shell code')


def main():
    release = (ROOT / '.github/workflows/release.yml').read_text(encoding='utf-8')
    build = (ROOT / '.github/workflows/build.yml').read_text(encoding='utf-8')
    arm64 = (ROOT / '.github/workflows/build-arm64.yml').read_text(encoding='utf-8')
    aur = (ROOT / '.github/workflows/aur-publish.yml').read_text(encoding='utf-8')
    ci = (ROOT / '.github/workflows/ci.yml').read_text(encoding='utf-8')
    flatpak_manifest = (ROOT / 'build-scripts/com.vesta.desktop.flatpak.yml').read_text(encoding='utf-8')

    config = json.loads((ROOT / '.releaserc').read_text(encoding='utf-8'))
    frontend = ci.split('\n  frontend:\n', 1)[1].split('\n  browser:\n', 1)[0]
    require('actions/setup-python@v6' in frontend and "python-version: '3.11'" in frontend
            and frontend.index('actions/setup-python@v6') < frontend.index('build-scripts/test_git_hooks.py'),
            'frontend hook tests must install Python 3.11 for the TOML scorecard parser')
    publish = next(plugin[1]['publishCmd'] for plugin in config['plugins']
                   if isinstance(plugin, list) and plugin[0] == '@semantic-release/exec')
    require("gh workflow run 'Build and Release' --ref '${branch.name}' -f release_tag='v${nextRelease.version}'"
            in publish, 'releases must dispatch the workflow from their release branch with the exact tag')

    require('cancel-in-progress: false' in release,
            'release runs must not cancel an active release')
    trigger = release.split('concurrency:', 1)[0]
    require('      - main\n' in trigger and '      - dev\n' in trigger
            and '  workflow_dispatch:' in trigger,
            'release.yml must trigger automatically on main (stable) and dev (prerelease) pushes, plus workflow_dispatch')
    scorecard_check = run_block(release, 'Validate generated scorecard')
    require('generate_scorecard.py --check' in scorecard_check
            and 'scorecard_db.py check' in scorecard_check
            and release.index('Validate generated scorecard') < release.index('Install frontend dependencies'),
            'release validation must catch stale scorecard artifacts before expensive frontend checks')
    require('gh release edit "$NEW_TAG" --prerelease' in release,
            'release.yml must hold new stable releases as pre-release until binary assets are uploaded')

    release_job_start = build.rfind('\n  release:\n')
    require(release_job_start >= 0, 'build workflow must define its final release job')
    release_job = build[release_job_start:]
    require("inputs.release_tag != '' || (github.event_name == 'push' && startsWith(github.ref, 'refs/tags/'))"
            in release_job, 'a manual run without a release tag must never publish')
    required_builds = ('build-linux', 'build-linux-arch', 'build-linux-flatpak', 'build-windows', 'smoke-deb', 'smoke-windows')
    for job in required_builds:
        require(f"needs.{job}.result == 'success'" in release_job,
                f'release publishing must require successful {job}')

    require('npx tauri bundle --bundles rpm --features vulkan --config "$RPM_CONFIG"' in build,
            'Linux prereleases must normalize RPM version/release via tauri bundle')
    require('sudo apt-get install -y flatpak flatpak-builder elfutils' in build,
            'Flatpak build must install elfutils for eu-strip and eu-elfcompress')
    require("runtime-version: '49'" in flatpak_manifest
            and 'org.gnome.Platform//49 org.gnome.Sdk//49' in build,
            'Flatpak manifest and CI workflow must target the supported GNOME 49 runtime')
    require('gh workflow run build-arm64.yml --ref "$ARM64_REF" -f release_tag="$RELEASE_TAG"' in release_job,
            'release job must trigger the non-blocking ARM64 workflow after upload')
    require('gh workflow run aur-publish.yml --ref main -f release_tag="$RELEASE_TAG"' in release_job,
            'release job must trigger aur-publish.yml with the exact release_tag after upload')
    require('gh release edit "$RELEASE_TAG" --prerelease=false --latest' in release_job,
            'release job must promote stable releases to latest only after binary assets are uploaded')
    require('workflow_run:' not in aur
            and 'Wait for active Build and Release run on main' in aur
            and 'curl --silent --fail --location --head "$ASSET_URL"' in aur,
            'aur-publish.yml must wait for active Build and Release runs on main and follow redirects when checking asset URL')

    require('Verify release tag matches source version' in release_job
            and 'TAG_VERSION="${RELEASE_TAG#v}"' in release_job
            and "PKGBUILD_VERSION=$(sed -n 's/^pkgver=//p'" in release_job
            and 'if [[ "$TAG_VERSION" != "$PKGBUILD_VERSION" ]]' in release_job,
            'release publishing must reject a tag that differs from PKGBUILD pkgver')

    fallback_start = release_job.find('- name: Prepare fallback release body')
    fallback_end = release_job.find('- name: Create Release and Upload Assets', fallback_start)
    fallback = release_job[fallback_start:fallback_end]
    require(fallback_start >= 0 and fallback_end > fallback_start
            and 'Source commit:' in fallback and 'git rev-parse HEAD' in fallback
            and '"$RELEASE_TAG" "$GITHUB_REPOSITORY" "$TAG_SHA"' in fallback,
            'fallback release notes must safely link to the checked-out source commit')
    require('CHANGELOG.md' not in fallback,
            'fallback release notes must not link to a changelog that is not generated')

    recovery = (ROOT / '.github/workflows/retry-arm64.yml').read_text(encoding='utf-8')
    require("github.event.workflow_run.run_attempt == 1" in recovery and
            "github.event.workflow_run.conclusion == 'failure'" in recovery and
            arm64.count("github.run_attempt == 1 && 'macos-15' || 'macos-26'") == 2,
            "Mac runner recovery must be limited to one fallback")
    for marker in ('build-windows-arm64:', 'smoke-windows-arm64:', 'build-macos-arm64:'):
        require(marker in arm64, f'ARM64 workflow must define {marker}')
    require("if: ${{ inputs.release_tag != '' }}" in arm64
            and 'gh release view "$RELEASE_TAG"' in arm64,
            'ARM64 workflow must never publish without release_tag or create an incomplete release')
    require("if: ${{ github.event_name == 'workflow_dispatch'" in arm64,
            'ARM64 build jobs must run only on workflow_dispatch')

    release_cli_conf = json.loads(
        (ROOT / 'apps/vesta-gui/src-tauri/tauri.release-cli.conf.json').read_text(encoding='utf-8')
    )
    require(release_cli_conf.get('bundle', {}).get('externalBin') == ['binaries/vesta-cli'],
            'tauri.release-cli.conf.json must declare binaries/vesta-cli as externalBin')
    windows_script = (ROOT / 'build-scripts/build_windows.ps1').read_text()
    require('tauri.release-cli.conf.json' in windows_script and 'vesta-cli-x86_64-unknown-linux-gnu' in build
            and 'vesta-cli-${{ matrix.target }}.exe' in build
            and 'tauri.shared-whisper.conf.json' in build,
            'build.yml must bundle vesta-cli in Linux and Windows installers')
    shared = json.loads((ROOT / 'apps/vesta-gui/src-tauri/tauri.shared-whisper.conf.json').read_text())['bundle']
    require(shared['externalBin'] == ['binaries/vesta-cli']
            and shared['resources']['../../../target/lib/vesta/libvesta-whisper.so'] == 'libvesta-whisper.so'
            and 'bash build-scripts/build_shared_cli.sh' in build
            and 'VESTA_SHARED_WHISPER: "1"' in build
            and 'require("./src-tauri/tauri.shared-whisper.conf.json").bundle' in build
            and 'check_shared_whisper.sh unpacked-rpm/usr' in build
            and 'check_shared_whisper.sh unpacked-deb/usr' in build
            and 'flatpak-files/libvesta-whisper.so /app/lib/vesta/libvesta-whisper.so' in flatpak_manifest,
            'Linux release packages must carry and check one private Whisper backend')
    require('dpkg-deb -c ../../target/release/bundle/deb/*.deb | grep -q' not in build
            and 'DEB_CONTENTS=$(dpkg-deb -c ../../target/release/bundle/deb/*.deb)' in build
            and "grep -q 'usr/bin/vesta-cli' <<< \"$DEB_CONTENTS\"" in build,
            'build.yml must buffer dpkg-deb -c output instead of piping into grep -q under pipefail')
    require('install -Dm755 flatpak-files/vesta-cli /app/bin/vesta-cli' in flatpak_manifest
            and 'cp "$CLI_BINARY" build-scripts/flatpak-files/vesta-cli' in build,
            'Flatpak packaging must include /app/bin/vesta-cli')
    require('vesta-cli-aarch64-pc-windows-msvc.exe' in arm64
            and 'vesta-cli-aarch64-apple-darwin' in arm64
            and 'Contents/MacOS/vesta-cli' in arm64
            and 'vesta-cli.exe' in arm64,
            'build-arm64.yml must bundle and smoke-check vesta-cli in Windows ARM64 and macOS ARM64 installers')

    require('needs: build-macos-arm64' in arm64 and 'smoke-macos:' in arm64
            and 'ditto "$mount_point"/*.app' in arm64
            and 'xcrun notarytool submit' in arm64 and 'xcrun stapler validate' in arm64
            and 'spctl --assess' in arm64, 'macOS verification must run on a separate runner')
    for workflow in (build, arm64):
        require('build_windows.ps1 -Target' in workflow and 'vars.VESTA_SIGN_WINDOWS' in workflow,
                'Windows release targets must share the signing path')
        for line in workflow.splitlines():
            if 'secrets.APPLE_' in line or 'secrets.WINDOWS_' in line:
                require('vars.VESTA_SIGN_' in line and "inputs.release_tag != ''" in line,
                        'Preview builds cannot receive signing credentials')
    require('Get-AuthenticodeSignature' in windows_script and 'TimeStamperCertificate' in windows_script
            and 'Remove-Item $identity.PSPath -DeleteKey' in windows_script,
            'Signed Windows releases require timestamp checks and key cleanup')
    require("ADDLOCAL=ALL" in build and "INSTALLDIR = (.+)$" in build
            and "MSI must install both binaries" in build,
            'MSI smoke test must select the CLI feature and verify the resolved install directory')
    require("Test-Path ../../build-scripts/build_windows.ps1" in arm64
            and "Signing requires a release tag" in arm64
            and "npx tauri build --target aarch64-pc-windows-msvc" in arm64,
            'ARM64 rebuilds of legacy tags need an unsigned fallback and a signing guard')
    sbom = release_job.find('generate_sbom.py release/vesta.cdx.json')
    require(0 <= sbom < release_job.find('sha256sum -- * > SHA256SUMS.txt'),
            'The SBOM must be present before release checksums are generated')
    check_shell_behavior(build, arm64)
    print('Release workflow safety checks passed (including executable shell fixtures).')


if __name__ == '__main__':
    main()
