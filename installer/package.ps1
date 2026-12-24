param([switch]$Sign)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Set-Location (Split-Path $PSScriptRoot)
$version = (cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json).packages |
    Where-Object name -eq 'jellyfin-client' | Select-Object -ExpandProperty version
if ($env:GITHUB_REF_TYPE -eq 'tag' -and $env:GITHUB_REF_NAME -ne "v$version") {
    throw "Tag must be v$version"
}
if ($Sign -and (!$env:JFC_UPDATE_PUBLIC_KEY -or !$env:TAURI_SIGNING_PRIVATE_KEY)) {
    throw 'Configure JFC_UPDATE_PUBLIC_KEY and TAURI_SIGNING_PRIVATE_KEY'
}

if ((rustc -vV) -match '^host: aarch64') {
    $arch, $setup, $manifest = 'aarch64', 'arm64', 'latest-arm64.json'
    $hash = '2D6C2BE4386B90A7F93340DF0382272B16769849E1002A055A85DBC7A31786D9'
} else {
    $arch, $setup, $manifest = 'x86_64', 'x64', 'latest.json'
    $hash = '9F7CB0C52E4E1297AA5AB2E33FE59273B81646A8D93B9361042D8D4C875D3AF5'
}
$work = New-Item -ItemType Directory -Force target/installer
$out = New-Item -ItemType Directory -Force target/dist
$archive = Join-Path $work mpv.7z
if (!(Test-Path $archive)) {
    Invoke-WebRequest "https://github.com/shinchiro/mpv-winbuild-cmake/releases/download/20261210/mpv-dev-$arch-20261210-git-afd386480c.7z" -OutFile $archive
}
if ((Get-FileHash $archive).Hash -ne $hash) {
    throw "Checksum mismatch. Remove $archive and retry."
}
7z e $archive "-o$work" -y libmpv-2.dll
Copy-Item LICENSE,target/release/jellyfin-client.exe $work
$repository = $env:GITHUB_REPOSITORY ?? 'thororen1234/Kasafin'
$name = "$($repository.Split('/')[-1])-$version-$setup-setup.exe"
$file = Join-Path $out $name
& "${env:ProgramFiles(x86)}\NSIS\makensis.exe" /V2 "/DVERSION=$version" "/DPAYLOAD=$work" "/DOUTPUT=$file" installer/windows.nsi
if ($Sign) {
    pnpm dlx @tauri-apps/cli@2.13.1 signer sign --app-version $version $file
    @{
        version = $version
        pub_date = [DateTime]::UtcNow.ToString("yyyy-MM-ddTHH:mm:ssZ")
        platforms = @{
            "windows-$arch" = @{
                signature = (Get-Content "$file.sig" -Raw).Trim()
                url = "https://github.com/$repository/releases/download/v$version/$name"
            }
        }
    } | ConvertTo-Json -Depth 4 | Set-Content "$out/$manifest" -Encoding utf8NoBOM
}
