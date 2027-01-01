# Install wordexact with its setup program as a user would, use it, and remove it again.
#   packaging/windows/test_install.ps1 -Setup wordexact-...-setup.exe
param([Parameter(Mandatory)][string]$Setup)
$ErrorActionPreference = "Stop"
function Check($ok, $what) { if (-not $ok) { throw "FAILED: $what" }; Write-Host "ok: $what" }

$dir = Join-Path $env:LOCALAPPDATA "Programs\wordexact"
$key = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\wordexact"
$p = Start-Process $Setup -ArgumentList "/S" -Wait -PassThru
Check ($p.ExitCode -eq 0) "setup ends with 0"
foreach ($f in "wordexact.exe", "wordexact-cli.exe", "uninstall.exe", "licenses\THIRD_PARTY_LICENSES.txt") {
  Check (Test-Path (Join-Path $dir $f)) "$f is installed"
}
$info = (Get-Item "$dir\wordexact.exe").VersionInfo
Check ($info.ProductName -eq "wordexact" -and $info.FileVersion) "wordexact.exe has a version ($($info.FileVersion))"
Check (Test-Path "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\wordexact.lnk") "it is in the Start menu"
Check ((Get-ItemProperty $key).DisplayVersion) "it is in the list of installed programs"
$open = (Get-ItemProperty "HKCU:\Software\Classes\wordexact.Document\shell\open\command")."(default)"
Check ($open -eq "`"$dir\wordexact.exe`" `"%1`"") ".wpd files open with it: $open"

$python = if (Get-Command python3 -ErrorAction SilentlyContinue) { "python3" } else { "python" }
& $python "$PSScriptRoot\..\..\scripts\test_windows_gui.py" --gui "$dir\wordexact.exe" --cli "$dir\wordexact-cli.exe"
Check ($LASTEXITCODE -eq 0) "a document is opened, edited and saved"

# A person's own file in the directory must survive.
Set-Content "$dir\mine.txt" "keep"
# The uninstaller runs from a copy in the temporary directory unless it is told its directory.
$p = Start-Process "$dir\uninstall.exe" -ArgumentList "/S", "_?=$dir" -Wait -PassThru
Check ($p.ExitCode -eq 0) "the uninstaller ends with 0"
$left = Get-ChildItem $dir -Recurse -File | ForEach-Object { $_.Name } | Where-Object { $_ -ne "uninstall.exe" }
Check ("$left" -eq "mine.txt") "only the person's own file is left: $left"
Check (-not (Test-Path $key)) "it is gone from the list of installed programs"
Check (-not (Test-Path "HKCU:\Software\Classes\wordexact.Document")) "the file type is gone"
Check (-not (Test-Path "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\wordexact.lnk")) "it is gone from the Start menu"
Remove-Item $dir -Recurse -Force
