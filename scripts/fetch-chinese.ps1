$ErrorActionPreference = 'Stop'
$path = Join-Path $PSScriptRoot '../assets/models/zh.tzf.gz'
$expected = '5C381DAB6ED388AC485C957835E3FE0D67EDAEBF00C98163B0666DABAB478EEA'
if ((Test-Path -LiteralPath $path) -and (Get-FileHash $path).Hash -eq $expected) { return }
$url = 'https://raw.githubusercontent.com/dkaraush/tinyasr/074a32767c4e9a1088355399156372b38ee09354/models/zh.tzf.gz'
$tmp = "$path.tmp"
curl.exe -fsSL --retry 3 -o $tmp $url
if ($LASTEXITCODE -ne 0 -or (Get-FileHash $tmp).Hash -ne $expected) {
    throw 'Chinese model download or checksum verification failed'
}
Move-Item -LiteralPath $tmp -Destination $path -Force
