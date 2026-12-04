param(
    [string]$OutputDirectory,
    [string]$SignThumbprint,
    [string]$SignPfxPath,
    [string]$SignPfxPassword,
    [string]$TimestampUrl = 'http://timestamp.digicert.com'
)

$ErrorActionPreference = 'Stop'
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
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
    if ($result.Status -ne 'Valid') {
        throw "Authenticode signing failed for '$FilePath': $($result.Status) ($($result.StatusMessage))"
    }
}

function Get-PinnedNupkg {
    param(
        [string]$Directory,
        [string]$Name,
        [string]$Version,
        [string]$Sha256
    )
    $file = Join-Path $Directory "$Name.$Version.nupkg"
    if (Test-Path -LiteralPath $file) {
        $actual = (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($actual -eq $Sha256) { return $file }
        Remove-Item -LiteralPath $file -Force
    }
    Invoke-WebRequest -Uri "https://www.nuget.org/api/v2/package/$Name/$Version" -OutFile $file -UseBasicParsing
    $actual = (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($actual -ne $Sha256) {
        throw "Unexpected SHA-256 for $Name $Version : $actual"
    }
    return $file
}

function Expand-PinnedEntry {
    param(
        [string]$Nupkg,
        [string]$Entry,
        [string]$Destination,
        [string]$Sha256
    )
    if (Test-Path -LiteralPath $Destination) {
        $actual = (Get-FileHash -LiteralPath $Destination -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($actual -eq $Sha256) { return }
        Remove-Item -LiteralPath $Destination -Force
    }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = [System.IO.Compression.ZipFile]::OpenRead($Nupkg)
    try {
        $item = $zip.GetEntry($Entry)
        if ($null -eq $item) { throw "Missing $Entry in $(Split-Path -Leaf $Nupkg)" }
        $stream = $item.Open()
        try {
            $output = [System.IO.File]::Create($Destination)
            try { $stream.CopyTo($output) } finally { $output.Dispose() }
        } finally { $stream.Dispose() }
    } finally { $zip.Dispose() }
    $actual = (Get-FileHash -LiteralPath $Destination -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($actual -ne $Sha256) {
        throw "Unexpected SHA-256 for $(Split-Path -Leaf $Destination): $actual"
    }
}

function Restore-LibreHardwareMonitor {
    param([string]$ExtractDirectory)
    $cache = Join-Path $repository 'target/lhm-restore'
    New-Item -ItemType Directory -Path $cache, $ExtractDirectory -Force | Out-Null
    $packages = @(
        @{ Name = 'LibreHardwareMonitorLib'; Version = '0.9.6'; Sha256 = '60db5e0d9135f4658b385cae139d3b9eaeac0a8e867d322d20b5dbe4c4039197' },
        @{ Name = 'HidSharp'; Version = '2.6.4'; Sha256 = 'cf55d4b4d7b42dc1d8496b7b592ba00d1ecd48a70bc07bd8dabd3e9976d108e7' },
        @{ Name = 'System.Memory'; Version = '4.6.3'; Sha256 = '26078aeb758c9ae985e8bf851f973026061da6a5eb4837204d0c2d2204c72955' },
        @{ Name = 'System.Runtime.CompilerServices.Unsafe'; Version = '6.1.2'; Sha256 = '5f6a7f53af3465f92beb6da873ebe0e496206c313313b98badee4355a6b25937' },
        @{ Name = 'RAMSPDToolkit-NDD'; Version = '1.4.2'; Sha256 = '57c893824a68c71538055f242586616d4205a671c300897c21b2a6f88270ce64' },
        @{ Name = 'DiskInfoToolkit'; Version = '1.1.2'; Sha256 = 'a997f0b3701e20b2ab9296e07ee4f74f877e75015277fb6bd314ade1e2c4db13' },
        @{ Name = 'BlackSharp.Core'; Version = '1.0.7'; Sha256 = '4f713fe18ee7c85a7c49f28309adaa815714333326aa81fd4d4a81619ecaa0ab' },
        @{ Name = 'System.Buffers'; Version = '4.6.1'; Sha256 = 'b00451e91d016fbec091ad1e361f3a7015e1d91d4047f7e48a74455b2a673d79' },
        @{ Name = 'System.Numerics.Vectors'; Version = '4.6.1'; Sha256 = '2bc500a86dcb02f2032d6d877f9e2d6e9e4a79080e57239b4198679d4031f2c7' }
    )
    $nupkgs = @{}
    foreach ($package in $packages) {
        $nupkgs[$package.Name] = Get-PinnedNupkg -Directory $cache -Name $package.Name -Version $package.Version -Sha256 $package.Sha256
    }
    $dlls = @(
        @{ Name = 'LibreHardwareMonitorLib'; Entry = 'runtimes/win-x64/lib/net472/LibreHardwareMonitorLib.dll'; File = 'LibreHardwareMonitorLib.dll'; Sha256 = '6ebc194316536ba61af5be24508ad9fcbb2ecc685e716c12e787c79530f66bf0' },
        @{ Name = 'HidSharp'; Entry = 'lib/net35/HidSharp.dll'; File = 'HidSharp.dll'; Sha256 = 'd86690efde30ea9179f669320f39148853793b743a98b531afeaf30598e22f54' },
        @{ Name = 'System.Memory'; Entry = 'lib/net462/System.Memory.dll'; File = 'System.Memory.dll'; Sha256 = 'd5e8e4866f9cfa66f7765660f84b210198893e55335487afe5ebda342c0e913d' },
        @{ Name = 'System.Runtime.CompilerServices.Unsafe'; Entry = 'lib/net462/System.Runtime.CompilerServices.Unsafe.dll'; File = 'System.Runtime.CompilerServices.Unsafe.dll'; Sha256 = '08cbd7278b66f1e68425a82d4b97181a4130d93e3dd91831407aba7212ccdacf' },
        @{ Name = 'RAMSPDToolkit-NDD'; Entry = 'lib/net472/RAMSPDToolkit-NDD.dll'; File = 'RAMSPDToolkit-NDD.dll'; Sha256 = 'b6882354c7c8ec186617e421507743dbfae09c5c1fc24cef76a1d0c0c26651de' },
        @{ Name = 'DiskInfoToolkit'; Entry = 'lib/net472/DiskInfoToolkit.dll'; File = 'DiskInfoToolkit.dll'; Sha256 = '1acbf51b3c10c51c986cf43021680d34a2e38d9a5ba652bcfa9a1b5f7fc09800' },
        @{ Name = 'BlackSharp.Core'; Entry = 'lib/net472/BlackSharp.Core.dll'; File = 'BlackSharp.Core.dll'; Sha256 = 'cafb93afcc8d8a367e21f619673d05c06887d8964867fed1371f02ded1cd3e23' },
        @{ Name = 'System.Buffers'; Entry = 'lib/net462/System.Buffers.dll'; File = 'System.Buffers.dll'; Sha256 = '2d78d770c9cb997199154ae8c018b9f1d1efbc86729f7264dde6dbad2a12cac3' },
        @{ Name = 'System.Numerics.Vectors'; Entry = 'lib/net462/System.Numerics.Vectors.dll'; File = 'System.Numerics.Vectors.dll'; Sha256 = '20c2fa81b8c70d651099d762954f285fd4f942e63b2d7217c145dab8d4b2f4c9' }
    )
    foreach ($dll in $dlls) {
        Expand-PinnedEntry -Nupkg $nupkgs[$dll.Name] -Entry $dll.Entry -Destination (Join-Path $ExtractDirectory $dll.File) -Sha256 $dll.Sha256
    }
    return $dlls | ForEach-Object { Join-Path $ExtractDirectory $_.File }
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
    Invoke-CodeSign -FilePath $cliBinary -Certificate $signingCert

    $lhmDir = Join-Path $objDir 'lhm'
    $lhmDlls = Restore-LibreHardwareMonitor -ExtractDirectory $lhmDir
    $lhmProbe = Join-Path $lhmDir 'ClockCap.Lhm.exe'
    $lhmProbeArgs = @(
        '/nologo', '/target:exe', '/platform:x64', '/optimize+', '/codepage:65001',
        '/warnaserror+', "/out:$lhmProbe",
        "/reference:$(Join-Path $framework 'System.Web.Extensions.dll')"
    )
    foreach ($dll in $lhmDlls) {
        $lhmProbeArgs += "/reference:$dll"
    }
    $lhmProbeArgs += (Join-Path $PSScriptRoot 'LhmProbe.cs')
    & $compiler @lhmProbeArgs
    if ($LASTEXITCODE -ne 0) { throw "ClockCap LHM probe build failed ($LASTEXITCODE)." }
    Invoke-CodeSign -FilePath $lhmProbe -Certificate $signingCert

    $parseCheck = Join-Path $objDir 'LibreTemperaturesCheck.exe'
    $parseCheckArgs = @(
        '/nologo', '/target:exe', '/platform:x64', '/optimize+', '/codepage:65001',
        '/warnaserror+', "/out:$parseCheck",
        "/reference:$(Join-Path $framework 'System.Web.Extensions.dll')",
        (Join-Path $PSScriptRoot 'Bridge.cs'),
        (Join-Path $PSScriptRoot 'LibreTemperatures.cs'),
        (Join-Path $PSScriptRoot 'LibreTemperaturesCheck.cs')
    )
    & $compiler @parseCheckArgs
    if ($LASTEXITCODE -ne 0) { throw "ClockCap temperature parse test build failed ($LASTEXITCODE)." }
    & $parseCheck
    if ($LASTEXITCODE -ne 0) { throw "ClockCap temperature parse test failed ($LASTEXITCODE)." }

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
        "/resource:$lhmProbe,ClockCap.lhm.ClockCap.Lhm.exe"
    )
    foreach ($dll in $lhmDlls) {
        $compilerArgs += "/resource:$dll,ClockCap.lhm.$(Split-Path -Leaf $dll)"
    }
    $compilerArgs += @(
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
    if ($null -ne $signingCert) {
        $signingCert.Dispose()
    }
    Pop-Location
}
