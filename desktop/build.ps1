param(
    [string]$OutputDirectory,
    [string]$SignThumbprint,
    [string]$SignPfxPath,
    [string]$SignPfxPassword,
    [string]$TimestampUrl = 'http://timestamp.digicert.com'
)

$ErrorActionPreference = 'Stop'
$repository = Split-Path -Parent $PSScriptRoot
if (-not $OutputDirectory) {
    $OutputDirectory = Join-Path $repository 'target/desktop'
}
$OutputDirectory = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDirectory)
$framework = Join-Path ([Environment]::GetFolderPath('Windows')) 'Microsoft.NET/Framework64/v4.0.30319'
$compiler = Join-Path $framework 'csc.exe'
if (-not (Test-Path -LiteralPath $compiler -PathType Leaf)) {
    throw 'The Windows x64 .NET Framework C# compiler is unavailable.'
}

function Resolve-SigningCertificate {
    if ($SignPfxPath) {
        if (-not (Test-Path -LiteralPath $SignPfxPath -PathType Leaf)) {
            throw "Signing PFX not found: $SignPfxPath"
        }
        $flags = [System.Security.Cryptography.X509Certificates.X509KeyStorageFlags]::Exportable
        return New-Object System.Security.Cryptography.X509Certificates.X509Certificate2($SignPfxPath, $SignPfxPassword, $flags)
    }
    if ($SignThumbprint) {
        $normalized = ($SignThumbprint -replace '\s', '').ToUpperInvariant()
        foreach ($storePath in @('Cert:\CurrentUser\My', 'Cert:\LocalMachine\My')) {
            $found = Get-ChildItem -Path $storePath -ErrorAction SilentlyContinue |
                Where-Object { $_.Thumbprint -eq $normalized -and $_.HasPrivateKey } |
                Select-Object -First 1
            if ($found) { return $found }
        }
        throw "Signing certificate with thumbprint '$SignThumbprint' was not found."
    }
    return $null
}

function Invoke-CodeSign {
    param([string]$FilePath, $Certificate)
    if ($null -eq $Certificate) { return }
    $signArgs = @{
        FilePath      = $FilePath
        Certificate   = $Certificate
        HashAlgorithm = 'SHA256'
    }
    if ($TimestampUrl) {
        $signArgs['TimestampServer'] = $TimestampUrl
    }
    $result = Set-AuthenticodeSignature @signArgs
    if ($result.Status -ne 'Valid' -and $result.Status -ne 'UnknownError') {
        throw "Authenticode signing failed for '$FilePath': $($result.Status) ($($result.StatusMessage))"
    }
}

$signingCert = Resolve-SigningCertificate

Push-Location -LiteralPath $repository
try {
    cargo build --release --target x86_64-pc-windows-msvc --bin clockcap
    if ($LASTEXITCODE -ne 0) { throw "ClockCap CLI build failed ($LASTEXITCODE)." }

    $cargoToml = Get-Content -LiteralPath (Join-Path $repository 'Cargo.toml') -Raw
    $versionMatch = [regex]::Match($cargoToml, '(?m)^\s*version\s*=\s*"([^"]+)"')
    $version = if ($versionMatch.Success) { $versionMatch.Groups[1].Value } else { '0.0.0' }
    $numericVersion = ($version -split '-')[0]
    if ($numericVersion -notmatch '^\d+\.\d+\.\d+(\.\d+)?$') { $numericVersion = '0.0.0' }
    $assemblyVersion = if (($numericVersion -split '\.').Count -eq 3) { "$numericVersion.0" } else { $numericVersion }

    $objDir = Join-Path $repository 'target/desktop-obj'
    New-Item -ItemType Directory -Path $objDir -Force | Out-Null
    $versionFile = Join-Path $objDir 'AssemblyVersion.cs'
    @(
        'using System.Reflection;'
        '[assembly: AssemblyTitle("ClockCap")]'
        '[assembly: AssemblyProduct("ClockCap")]'
        "[assembly: AssemblyVersion(`"$assemblyVersion`")]"
        "[assembly: AssemblyFileVersion(`"$assemblyVersion`")]"
        "[assembly: AssemblyInformationalVersion(`"$version`")]"
    ) | Set-Content -LiteralPath $versionFile -Encoding UTF8

    $cliBinary = Join-Path $repository 'target/x86_64-pc-windows-msvc/release/clockcap.exe'
    $licenseFile = Join-Path $repository 'LICENSE'
    Invoke-CodeSign -FilePath $cliBinary -Certificate $signingCert

    New-Item -ItemType Directory -Path $OutputDirectory -Force | Out-Null
    foreach ($legacy in @('ClockCap.Desktop.exe', 'clockcap.exe', 'LICENSE')) {
        $legacyPath = Join-Path $OutputDirectory $legacy
        if (Test-Path -LiteralPath $legacyPath -PathType Leaf) {
            Remove-Item -LiteralPath $legacyPath -Force -ErrorAction SilentlyContinue
        }
    }
    $desktop = Join-Path $OutputDirectory 'ClockCap.exe'
    $compilerArgs = @(
        '/nologo', '/target:winexe', '/platform:x64', '/optimize+', '/codepage:65001',
        '/warnaserror+', "/out:$desktop",
        "/win32icon:$(Join-Path $PSScriptRoot 'ClockCap.ico')",
        "/win32manifest:$(Join-Path $PSScriptRoot 'app.manifest')",
        "/reference:$(Join-Path $framework 'WPF/PresentationFramework.dll')",
        "/reference:$(Join-Path $framework 'WPF/PresentationCore.dll')",
        "/reference:$(Join-Path $framework 'WPF/WindowsBase.dll')",
        "/reference:$(Join-Path $framework 'System.Xaml.dll')",
        "/reference:$(Join-Path $framework 'System.Web.Extensions.dll')",
        "/reference:$(Join-Path $framework 'System.Windows.Forms.dll')",
        "/reference:$(Join-Path $framework 'System.Drawing.dll')",
        "/resource:$(Join-Path $PSScriptRoot 'Theme.xaml'),ClockCap.Theme.xaml",
        "/resource:$(Join-Path $PSScriptRoot 'MainWindow.xaml'),ClockCap.MainWindow.xaml",
        "/resource:$(Join-Path $PSScriptRoot 'ClockCap.ico'),ClockCap.ClockCap.ico",
        "/resource:$cliBinary,ClockCap.clockcap.exe",
        "/resource:$licenseFile,ClockCap.LICENSE",
        (Join-Path $PSScriptRoot 'Bridge.cs'),
        (Join-Path $PSScriptRoot 'LibreTemperatures.cs'),
        (Join-Path $PSScriptRoot 'Updater.cs'),
        (Join-Path $PSScriptRoot 'TrayAndStartup.cs'),
        (Join-Path $PSScriptRoot 'Program.cs'),
        $versionFile
    )
    & $compiler @compilerArgs
    if ($LASTEXITCODE -ne 0) { throw "ClockCap desktop build failed ($LASTEXITCODE)." }
    Invoke-CodeSign -FilePath $desktop -Certificate $signingCert
    Write-Output $desktop
}
finally {
    Pop-Location
}
