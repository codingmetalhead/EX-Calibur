# Genera assets\icon.ico a partir de sources\excaliburlogo.png
# respetando la proporcion del logo (sin estirarlo) y con varias resoluciones.
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")

$src = "sources\excaliburlogo.png"
$out = "assets\icon.ico"
$tmp = Join-Path ".\_temp" "aw-icon"
New-Item -ItemType Directory -Force $tmp | Out-Null

# lienzo cuadrado transparente con el logo centrado y sin deformar
& ffmpeg -y -v error -i $src -vf "scale=-1:232:flags=lanczos,pad=256:256:(ow-iw)/2:(oh-ih)/2:color=black@0.0" "$tmp\base.png"
if ($LASTEXITCODE -ne 0) { throw "ffmpeg fallo" }

$sizes = 16, 24, 32, 48, 64, 128, 256
$pngs = @()
foreach ($s in $sizes) {
    $f = "$tmp\$s.png"
    & ffmpeg -y -v error -i "$tmp\base.png" -vf "scale=$($s):$($s):flags=lanczos" $f
    if ($LASTEXITCODE -ne 0) { throw "ffmpeg fallo en $s" }
    $pngs += $f
}

# ensamblar ICO (PNG dentro de ICO)
$ms = New-Object System.IO.MemoryStream
$bw = New-Object System.IO.BinaryWriter($ms)
$bw.Write([UInt16]0)              # reserved
$bw.Write([UInt16]1)              # type = icon
$bw.Write([UInt16]$sizes.Count)   # count

$offset = 6 + 16 * $sizes.Count
$datas = @()
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $bytes = [System.IO.File]::ReadAllBytes($pngs[$i])
    $datas += ,$bytes
    $s = $sizes[$i]
    $bw.Write([Byte]$(if ($s -ge 256) { 0 } else { $s }))  # width
    $bw.Write([Byte]$(if ($s -ge 256) { 0 } else { $s }))  # height
    $bw.Write([Byte]0)            # colors
    $bw.Write([Byte]0)            # reserved
    $bw.Write([UInt16]1)          # planes
    $bw.Write([UInt16]32)         # bpp
    $bw.Write([UInt32]$bytes.Length)
    $bw.Write([UInt32]$offset)
    $offset += $bytes.Length
}
foreach ($d in $datas) { $bw.Write($d) }
$bw.Flush()
New-Item -ItemType Directory -Force (Split-Path $out) | Out-Null
[System.IO.File]::WriteAllBytes((Resolve-Path ".").Path + "\" + $out, $ms.ToArray())
$bw.Close(); $ms.Close()

Remove-Item -Recurse -Force $tmp
"OK -> $out ($([math]::Round((Get-Item $out).Length / 1KB, 1)) KB)"
