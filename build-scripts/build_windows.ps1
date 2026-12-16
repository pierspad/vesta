# Run inside apps/vesta-gui on an ephemeral Windows runner.
param([string]$Target, [string]$Bundles)
$ErrorActionPreference = 'Stop'
$config = 'src-tauri/tauri.release-cli.conf.json'
$pfx = Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString() + '.pfx')
$cert = $null
try {
    if ($env:SIGN_RELEASE -eq 'true') {
        if (!$env:WINDOWS_CERTIFICATE -or !$env:WINDOWS_CERTIFICATE_PASSWORD) {
            throw 'Windows signing requested but credentials are missing'
        }
        [IO.File]::WriteAllBytes($pfx, [Convert]::FromBase64String($env:WINDOWS_CERTIFICATE))
        $password = ConvertTo-SecureString $env:WINDOWS_CERTIFICATE_PASSWORD -AsPlainText -Force
        Remove-Item Env:WINDOWS_CERTIFICATE, Env:WINDOWS_CERTIFICATE_PASSWORD
        $imported = Import-PfxCertificate -FilePath $pfx -Password $password -CertStoreLocation Cert:\CurrentUser\My
        Remove-Item $pfx
        $cert = @($imported | Where-Object HasPrivateKey)
        if ($cert.Count -ne 1) { throw 'Expected one code signing identity' }
        $cert = $cert[0]
        $settings = Get-Content $config -Raw | ConvertFrom-Json -AsHashtable
        $settings.bundle.windows = @{
            certificateThumbprint = $cert.Thumbprint
            digestAlgorithm = 'sha256'
            timestampUrl = 'http://timestamp.digicert.com'
            tsp = $true
        }
        $config = Join-Path $env:RUNNER_TEMP 'signing.json'
        $settings | ConvertTo-Json -Depth 10 | Set-Content $config
        $cli = "src-tauri/binaries/vesta-cli-$Target.exe"
        $tool = Get-ChildItem "${env:ProgramFiles(x86)}/Windows Kits/10/bin/*/x64/signtool.exe" |
            Sort-Object FullName -Descending | Select-Object -First 1
        & $tool.FullName sign /sha1 $cert.Thumbprint /fd sha256 /tr $settings.bundle.windows.timestampUrl /td sha256 $cli
        if ($LASTEXITCODE) { throw 'CLI signing failed' }
    }
    npx tauri build --target $Target --bundles $Bundles --config $config '--' --locked
    if ($LASTEXITCODE) { throw 'Windows build failed' }
    if ($cert) {
        $bin = "../../target/$Target/release"
        $files = @(Get-Item "$bin/vesta.exe", $cli)
        $files += Get-ChildItem "$bin/bundle" -Recurse -File -Include '*.exe','*.msi'
        if ($files.Count -lt 3) { throw 'Missing Windows installer' }
        foreach ($file in $files) {
            $sig = Get-AuthenticodeSignature $file.FullName
            if ($sig.Status -ne 'Valid' -or $sig.SignerCertificate.Thumbprint -ne $cert.Thumbprint -or !$sig.TimeStamperCertificate) {
                throw "Invalid or untimestamped signature on $file"
            }
        }
    }
} finally {
    if (Test-Path $pfx) { Remove-Item $pfx }
    foreach ($identity in $cert) { Remove-Item $identity.PSPath -DeleteKey }
}
