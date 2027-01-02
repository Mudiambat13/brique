# Installs `brique` and `stone` in %USERPROFILE%\.brique\bin, and adds it to the
# PATH of the user.
#
#   irm https://github.com/Mudiambat13/brique/releases/latest/download/install.ps1 | iex
#
# $env:BRIQUE_VERSION = "0.22.0"  installs that version instead of the latest one
# $env:BRIQUE_HOME = "C:\dir"     installs in C:\dir\bin
# $env:BRIQUE_DOWNLOAD = "URL"    takes the files from there

# In a block, so that variables stay here and a download cut short runs nothing.
& {
    $ErrorActionPreference = "Stop"
    $ProgressPreference = "SilentlyContinue" # it slows downloads a lot
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

    if (-not [Environment]::Is64BitOperatingSystem) {
        throw "brique: no ready-made version for 32-bit Windows"
    }
    $releases = "https://github.com/Mudiambat13/brique/releases"
    if ($env:BRIQUE_DOWNLOAD) { $from = $env:BRIQUE_DOWNLOAD }
    elseif ($env:BRIQUE_VERSION) { $from = "$releases/download/v" + $env:BRIQUE_VERSION.TrimStart("v") }
    else { $from = "$releases/latest/download" }
    $root = if ($env:BRIQUE_HOME) { $env:BRIQUE_HOME } else { Join-Path $env:USERPROFILE ".brique" }
    $bin = Join-Path $root "bin"
    $name = "brique-x86_64-windows"

    $tmp = Join-Path ([IO.Path]::GetTempPath()) ("brique-" + [Guid]::NewGuid())
    New-Item -ItemType Directory $tmp | Out-Null
    try {
        Write-Host "Downloading $from/$name.zip"
        $zip = Join-Path $tmp "$name.zip"
        $sums = Join-Path $tmp "SHA256SUMS"
        Invoke-WebRequest -UseBasicParsing "$from/$name.zip" -OutFile $zip
        Invoke-WebRequest -UseBasicParsing "$from/SHA256SUMS" -OutFile $sums

        $expected = Get-Content $sums | ForEach-Object {
            $hash, $file = $_ -split "\s+\*?", 2
            if ($file -eq "$name.zip") { $hash }
        }
        $actual = (Get-FileHash $zip -Algorithm SHA256).Hash
        if (-not $expected -or $expected -ne $actual) {
            throw "brique: the checksum of $name.zip is wrong; nothing was installed"
        }

        Expand-Archive $zip $tmp
        New-Item -ItemType Directory -Force $bin | Out-Null
        foreach ($program in "brique.exe", "stone.exe") {
            $target = Join-Path $bin $program
            # a running program cannot be replaced, but it can be renamed
            if (Test-Path $target) {
                Remove-Item "$target.old" -ErrorAction SilentlyContinue
                Move-Item -Force $target "$target.old"
            }
            Copy-Item (Join-Path $tmp "$name\$program") $target
            Remove-Item "$target.old" -ErrorAction SilentlyContinue
        }
    }
    finally {
        Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
    }
    $version = & (Join-Path $bin "brique.exe") --version
    Write-Host "Installed $version in $bin"

    # Written as it is stored, so that parts such as %JAVA_HOME% stay as they are.
    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey("Environment", $true)
    $path = [string]$key.GetValue("Path", "", "DoNotExpandEnvironmentNames")
    if (($path -split ";") -notcontains $bin) {
        $new = if ($path) { "$bin;$path" } else { $bin }
        $key.SetValue("Path", $new, "ExpandString")
        # tells the other programs that the environment changed
        [Environment]::SetEnvironmentVariable("BRIQUE_INSTALL", "1", "User")
        [Environment]::SetEnvironmentVariable("BRIQUE_INSTALL", $null, "User")
        Write-Host "Added to your PATH: open a new terminal to use it."
    }
    $key.Close()
    $env:Path = "$bin;$env:Path"
}
