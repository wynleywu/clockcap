param([string]$OutputDirectory)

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
        "/reference:$(Join-Path $framework 'WPF/PresentationFramework.dll')",
        "/reference:$(Join-Path $framework 'WPF/PresentationCore.dll')",
        "/reference:$(Join-Path $framework 'WPF/WindowsBase.dll')",
        "/reference:$(Join-Path $framework 'System.Xaml.dll')",
        "/reference:$(Join-Path $framework 'System.Web.Extensions.dll')",
        "/resource:$(Join-Path $PSScriptRoot 'Theme.xaml'),ClockCap.Theme.xaml",
        "/resource:$(Join-Path $PSScriptRoot 'MainWindow.xaml'),ClockCap.MainWindow.xaml",
        "/resource:$(Join-Path $PSScriptRoot 'ClockCap.ico'),ClockCap.ClockCap.ico",
        "/resource:$cliBinary,ClockCap.clockcap.exe",
        "/resource:$licenseFile,ClockCap.LICENSE",
        (Join-Path $PSScriptRoot 'Bridge.cs'),
        (Join-Path $PSScriptRoot 'Updater.cs'),
        (Join-Path $PSScriptRoot 'Program.cs'),
        $versionFile
    )
    & $compiler @compilerArgs
    if ($LASTEXITCODE -ne 0) { throw "ClockCap desktop build failed ($LASTEXITCODE)." }
    Write-Output $desktop
}
finally {
    Pop-Location
}
