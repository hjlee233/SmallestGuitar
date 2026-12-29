# Create shortcuts for this project's release build only.
$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
$exe = Join-Path $root 'target\release\smallest_guitar.exe'
if (-not (Test-Path -LiteralPath $exe)) {
    Push-Location $root
    try {
        cargo build --release
        if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
    } finally { Pop-Location }
}
$folders = @(
    $root,
    [Environment]::GetFolderPath('Desktop'),
    (Join-Path ([Environment]::GetFolderPath('Programs')) 'Smallest Strings')
)
$shell = New-Object -ComObject WScript.Shell
foreach ($folder in $folders) {
    New-Item -ItemType Directory -Force -Path $folder | Out-Null
    $link = $shell.CreateShortcut((Join-Path $folder 'Smallest Guitar.lnk'))
    $link.TargetPath = $exe
    $link.WorkingDirectory = $root
    $link.IconLocation = Join-Path $root 'assets\guitar.ico'
    $link.Description = 'Physically modelled acoustic guitar'
    $link.Save()
    Write-Host "Created $($link.FullName)"
}
