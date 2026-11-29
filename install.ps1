$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$Repo = 'A15Media/nocturne'

function Step($m) { Write-Host "`n==> $m" -ForegroundColor Magenta }
function Ok($m) { Write-Host "    $m" -ForegroundColor Green }
function Refresh-Path {
    $env:Path = [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' + [Environment]::GetEnvironmentVariable('Path', 'User')
}
function Add-UserPath($dir) {
    if (-not $dir -or -not (Test-Path $dir)) { return }
    $u = [Environment]::GetEnvironmentVariable('Path', 'User')
    if (($u -split ';') -notcontains $dir) {
        [Environment]::SetEnvironmentVariable('Path', ($u.TrimEnd(';') + ';' + $dir).TrimStart(';'), 'User')
    }
    if (($env:Path -split ';') -notcontains $dir) { $env:Path += ";$dir" }
}
function Find-Python {
    $c = Get-Command python -ErrorAction SilentlyContinue | Where-Object { $_.Source -notmatch 'WindowsApps' } | Select-Object -First 1
    if ($c) { return $c.Source }
    foreach ($p in "$env:LOCALAPPDATA\Programs\Python\Python312\python.exe", "$env:ProgramFiles\Python312\python.exe") {
        if (Test-Path $p) { return $p }
    }
}

if (-not (Get-Command winget -ErrorAction SilentlyContinue)) {
    throw 'winget is missing. Install "App Installer" from the Microsoft Store, then run this again.'
}
$wg = @('-e', '--silent', '--accept-source-agreements', '--accept-package-agreements')

Step 'ffmpeg'
if (Get-Command ffmpeg -ErrorAction SilentlyContinue) { Ok 'already installed' }
else { winget install --id Gyan.FFmpeg @wg | Out-Null; Refresh-Path; Ok 'installed' }

Step 'Python'
$py = Find-Python
if ($py) { Ok "found $py" }
else {
    winget install --id Python.Python.3.12 --scope user @wg | Out-Null
    Refresh-Path
    $py = Find-Python
    if (-not $py) { throw 'Python installed but not found. Open a new PowerShell window and run this again.' }
    Ok "installed $py"
}
Add-UserPath (Split-Path $py)

Step 'yt-dlp + curl_cffi (downloads, search, browser impersonation)'
& $py -m pip install -U --disable-pip-version-check -q yt-dlp curl_cffi 2>$null
if ($LASTEXITCODE -ne 0) {
    & $py -m pip install -U --user --disable-pip-version-check -q yt-dlp curl_cffi
    if ($LASTEXITCODE -ne 0) { throw 'pip install failed' }
    Add-UserPath (& $py -c "import sysconfig; print(sysconfig.get_path('scripts', 'nt_user'))")
}
Add-UserPath (Join-Path (Split-Path $py) 'Scripts')
Ok ("yt-dlp " + (& $py -m yt_dlp --version))

Step 'Calculator (latest release)'
$rel = Invoke-RestMethod "https://api.github.com/repos/$Repo/releases/latest" -Headers @{ 'User-Agent' = 'nocturne-installer' }
$asset = $rel.assets | Where-Object { $_.name -like '*setup.exe' } | Select-Object -First 1
if (-not $asset) { throw "No installer found in the latest release of $Repo" }
$exe = Join-Path $env:TEMP $asset.name
Invoke-WebRequest $asset.browser_download_url -OutFile $exe -UseBasicParsing
Start-Process $exe -ArgumentList '/S' -Wait
Remove-Item $exe -Force
Ok "installed $($rel.tag_name)"

Write-Host "`nDone." -ForegroundColor Green
Write-Host 'Open "Calculator" from the Start menu (it looks like the normal one).'
Write-Host 'First run: type a code of 12+ keys, HOLD = for a second, repeat, HOLD = again.'
Write-Host 'Then write down the 40-digit recovery key it shows you.'
