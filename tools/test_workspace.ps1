[CmdletBinding(DefaultParameterSetName = 'Create')]
param(
    [Parameter(ParameterSetName = 'Create')]
    [switch]$Large,

    [Parameter(Mandatory, ParameterSetName = 'Clean')]
    [string]$Clean
)

$ErrorActionPreference = 'Stop'
$tempRoot = (Get-Item -LiteralPath ([IO.Path]::GetTempPath())).FullName
$marker = '.explorer-test-workspace'

function Remove-TestTree([System.IO.DirectoryInfo]$Directory) {
    # Inspect one level at a time so junctions never lead outside the workspace.
    foreach ($item in (Get-ChildItem -LiteralPath $Directory.FullName -Force)) {
        if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) {
            throw "Usun link z katalogu testowego przed sprzataniem: $($item.FullName)"
        }
        if ($item.PSIsContainer) {
            Remove-TestTree $item
        } elseif ($item.FullName -ne $markerPath) {
            Remove-Item -LiteralPath $item.FullName -Force
        }
    }
    if ($Directory.FullName -eq $workspace) {
        Remove-Item -LiteralPath $markerPath
    }
    # Non-recursive deletion also refuses a directory that gained new children.
    [IO.Directory]::Delete($Directory.FullName)
}

if ($PSCmdlet.ParameterSetName -eq 'Clean') {
    $folder = Get-Item -LiteralPath $Clean -Force
    if (-not $folder.PSIsContainer -or $folder.Name -cnotmatch '^explorer-test-[a-f0-9]{32}$' -or
        $folder.Parent.FullName.TrimEnd('\') -ne $tempRoot.TrimEnd('\') -or
        ($folder.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw 'Sciezka nie wskazuje na katalog utworzony przez test_workspace.ps1.'
    }
    $workspace = $folder.FullName
    $markerPath = Join-Path $workspace $marker
    $stamp = Get-Item -LiteralPath $markerPath -Force
    if ($stamp.PSIsContainer -or ($stamp.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
        [IO.File]::ReadAllText($markerPath) -cne $folder.Name) {
        throw 'Niepoprawny znacznik katalogu testowego.'
    }
    Remove-TestTree $folder
    return
}

$name = 'explorer-test-' + [guid]::NewGuid().ToString('N')
$workspace = Join-Path $tempRoot $name
$null = New-Item -ItemType Directory -Path $workspace
[IO.File]::WriteAllText((Join-Path $workspace $marker), $name)
try {
    foreach ($subdir in 'Pusty folder', 'Zrodlo', 'Cel') {
        $null = [IO.Directory]::CreateDirectory((Join-Path $workspace $subdir))
    }
    [IO.File]::WriteAllText((Join-Path $workspace 'Zażółć plik.txt'), 'Plik testowy')
    [IO.File]::WriteAllText((Join-Path $workspace 'Zrodlo\kopia.txt'), 'A')
    [IO.File]::WriteAllText((Join-Path $workspace 'Cel\kopia.txt'), 'B')
    if ($Large) {
        $many = [IO.Directory]::CreateDirectory((Join-Path $workspace '5000 plikow'))
        for ($i = 1; $i -le 5000; $i++) {
            [IO.File]::WriteAllText((Join-Path $many.FullName ('plik-{0:D4}.txt' -f $i)), '')
        }
    }
} catch {
    Write-Warning "Nieukonczony katalog testowy: $workspace"
    throw
}
$workspace
