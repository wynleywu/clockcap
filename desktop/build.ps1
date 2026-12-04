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

    New-Item -ItemType Directory -Path $OutputDirectory -Force | Out-Null
    $desktop = Join-Path $OutputDirectory 'ClockCap.Desktop.exe'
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
        (Join-Path $PSScriptRoot 'Bridge.cs'),
        (Join-Path $PSScriptRoot 'Program.cs')
    )
    & $compiler @compilerArgs
    if ($LASTEXITCODE -ne 0) { throw "ClockCap desktop build failed ($LASTEXITCODE)." }
    Copy-Item -LiteralPath (Join-Path $repository 'target/x86_64-pc-windows-msvc/release/clockcap.exe') -Destination (Join-Path $OutputDirectory 'clockcap.exe') -Force
    Copy-Item -LiteralPath (Join-Path $repository 'LICENSE') -Destination (Join-Path $OutputDirectory 'LICENSE') -Force
    Write-Output $desktop
}
finally {
    Pop-Location
}
