# Genera el icono de MuxForge con GDI+: assets\icon.png (256 px), assets\icon.ico (16–256 px)
# y assets\icon_64.rgba (RGBA crudo para el icono de la ventana, sin decodificar PNG en la app).
# Idea: tres pistas (vídeo azul, audio verde, subtítulos ámbar) que se funden en una flecha.
Add-Type -AssemblyName System.Drawing
$dir = Split-Path $MyInvocation.MyCommand.Path

function Draw-Icon([int]$size) {
    $bmp = New-Object System.Drawing.Bitmap $size, $size, ([System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = 'AntiAlias'
    $g.Clear([System.Drawing.Color]::Transparent)
    $s = $size / 256.0

    # Fondo: cuadrado redondeado con degradado pizarra.
    $r = 52 * $s; $m = 8 * $s; $w = $size - 2 * $m
    $path = New-Object System.Drawing.Drawing2D.GraphicsPath
    $path.AddArc($m, $m, $r, $r, 180, 90)
    $path.AddArc($m + $w - $r, $m, $r, $r, 270, 90)
    $path.AddArc($m + $w - $r, $m + $w - $r, $r, $r, 0, 90)
    $path.AddArc($m, $m + $w - $r, $r, $r, 90, 90)
    $path.CloseFigure()
    $bg = New-Object System.Drawing.Drawing2D.LinearGradientBrush (New-Object System.Drawing.PointF 0, 0), (New-Object System.Drawing.PointF 0, $size), ([System.Drawing.Color]::FromArgb(255, 44, 58, 82)), ([System.Drawing.Color]::FromArgb(255, 22, 28, 40))
    $g.FillPath($bg, $path)

    # Tres pistas que convergen en un punto y salen como una flecha.
    $colors = @(
        [System.Drawing.Color]::FromArgb(255, 80, 160, 255),   # vídeo
        [System.Drawing.Color]::FromArgb(255, 80, 200, 120),   # audio
        [System.Drawing.Color]::FromArgb(255, 235, 175, 50)    # subtítulos
    )
    $ys = @(78, 128, 178)
    $join = New-Object System.Drawing.PointF (150 * $s), (128 * $s)
    for ($i = 0; $i -lt 3; $i++) {
        $pen = New-Object System.Drawing.Pen $colors[$i], (22 * $s)
        $pen.StartCap = 'Round'; $pen.EndCap = 'Round'; $pen.LineJoin = 'Round'
        $p1 = New-Object System.Drawing.PointF (48 * $s), ($ys[$i] * $s)
        $p2 = New-Object System.Drawing.PointF (100 * $s), ($ys[$i] * $s)
        $g.DrawLines($pen, [System.Drawing.PointF[]]@($p1, $p2, $join))
        $pen.Dispose()
    }
    # Flecha blanca de salida.
    $white = New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::FromArgb(255, 245, 247, 250))
    $penW = New-Object System.Drawing.Pen ([System.Drawing.Color]::FromArgb(255, 245, 247, 250)), (24 * $s)
    $penW.StartCap = 'Round'; $penW.EndCap = 'Flat'
    $g.DrawLine($penW, $join, (New-Object System.Drawing.PointF (180 * $s), (128 * $s)))
    $head = [System.Drawing.PointF[]]@(
        (New-Object System.Drawing.PointF (172 * $s), (88 * $s)),
        (New-Object System.Drawing.PointF (218 * $s), (128 * $s)),
        (New-Object System.Drawing.PointF (172 * $s), (168 * $s))
    )
    $g.FillPolygon($white, $head)
    $g.Dispose()
    return $bmp
}

function Get-PngBytes($bmp) {
    $ms = New-Object System.IO.MemoryStream
    $bmp.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
    return , $ms.ToArray()
}

# PNG grande.
$big = Draw-Icon 256
$big.Save("$dir\icon.png", [System.Drawing.Imaging.ImageFormat]::Png)

# ICO con entradas PNG (válido desde Windows Vista).
$sizes = @(16, 24, 32, 48, 64, 128, 256)
$images = foreach ($n in $sizes) { , (Get-PngBytes (Draw-Icon $n)) }
$out = New-Object System.IO.MemoryStream
$bw = New-Object System.IO.BinaryWriter $out
$bw.Write([uint16]0); $bw.Write([uint16]1); $bw.Write([uint16]$sizes.Count)
$offset = 6 + 16 * $sizes.Count
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $n = $sizes[$i]; $len = $images[$i].Length
    $bw.Write([byte]($n % 256)); $bw.Write([byte]($n % 256)); $bw.Write([byte]0); $bw.Write([byte]0)
    $bw.Write([uint16]1); $bw.Write([uint16]32); $bw.Write([uint32]$len); $bw.Write([uint32]$offset)
    $offset += $len
}
foreach ($img in $images) { $bw.Write($img) }
[IO.File]::WriteAllBytes("$dir\icon.ico", $out.ToArray())

# RGBA crudo 64×64 para la ventana.
$small = Draw-Icon 64
$rgba = New-Object byte[] (64 * 64 * 4)
for ($y = 0; $y -lt 64; $y++) { for ($x = 0; $x -lt 64; $x++) {
    $c = $small.GetPixel($x, $y); $k = ($y * 64 + $x) * 4
    $rgba[$k] = $c.R; $rgba[$k + 1] = $c.G; $rgba[$k + 2] = $c.B; $rgba[$k + 3] = $c.A
} }
[IO.File]::WriteAllBytes("$dir\icon_64.rgba", $rgba)
