# Windows PowerShell 5.1; uses only the Windows System.Drawing assembly.
# Each frame is drawn at its own native resolution. No fonts in the icon.
[CmdletBinding()]
param(
    [string]$OutputPath = '',
    [string]$PreviewPath = 'C:\Users\PADRE\AppData\Local\Temp\claude\f49b78686fdb05e6\ddfc79e6-7f0b-438e-a6cd-76c5010b3890\scratchpad\mdLister-icon-preview.png'
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
if ([string]::IsNullOrWhiteSpace($OutputPath)) {
    $OutputPath = Join-Path (Split-Path -Parent $PSScriptRoot) 'assets\icon.ico'
}

function Get-Edge([double]$Value, [int]$Size) {
    $v = $Value * $Size / 16.0
    if ($Size -le 32) { $v = [Math]::Round($v, [MidpointRounding]::AwayFromZero) }
    return [single]$v
}

function New-IconFrame([int]$Size) {
    $bitmap = [System.Drawing.Bitmap]::new($Size, $Size, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = $null
    $tile = $null
    $gradient = $null
    $mark = $null
    $white = $null
    try {
        $g = [System.Drawing.Graphics]::FromImage($bitmap)
        $g.Clear([System.Drawing.Color]::Transparent)
        $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
        $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::Default
        $g.CompositingQuality = [System.Drawing.Drawing2D.CompositingQuality]::HighQuality
        # Transparent corners, no border or shadow. Coordinates describe pixel edges.
        $inset = [single]($Size / 32.0)
        $side = [single]($Size - 2 * $inset)
        $diameter = [single]($Size * 0.38)
        $far = [single]($inset + $side - $diameter)
        $tile = [System.Drawing.Drawing2D.GraphicsPath]::new()
        $tile.AddArc($inset, $inset, $diameter, $diameter, 180, 90)
        $tile.AddArc($far, $inset, $diameter, $diameter, 270, 90)
        $tile.AddArc($far, $far, $diameter, $diameter, 0, 90)
        $tile.AddArc($inset, $far, $diameter, $diameter, 90, 90)
        $tile.CloseFigure()
        $rect = [System.Drawing.RectangleF]::new($inset, $inset, $side, $side)
        $gradient = [System.Drawing.Drawing2D.LinearGradientBrush]::new(
            $rect,
            [System.Drawing.ColorTranslator]::FromHtml('#3B4CCA'),
            [System.Drawing.ColorTranslator]::FromHtml('#1E2A78'),
            [single]45.0)
        $g.FillPath($gradient, $tile)

        # A filled M silhouette. Snap straight edges at 16/24/32 pixels;
        # diagonal vertices retain subpixel precision for a symmetric valley.
        $left = Get-Edge 2 $Size
        $innerLeft = Get-Edge 4 $Size
        $innerRight = Get-Edge 7 $Size
        $right = Get-Edge 9 $Size
        $center = [single](($left + $right) / 2.0)
        $top = Get-Edge 5 $Size
        $bottom = Get-Edge 11 $Size
        $height = [single]($bottom - $top)
        $upperValley = [single]($top + $height * 0.42)
        $shoulder = [single]($top + $height * 0.53)
        $lowerValley = [single]($top + $height * 0.86)
        $mPoints = [System.Drawing.PointF[]]@(
            [System.Drawing.PointF]::new($left, $bottom),
            [System.Drawing.PointF]::new($left, $top),
            [System.Drawing.PointF]::new($innerLeft, $top),
            [System.Drawing.PointF]::new($center, $upperValley),
            [System.Drawing.PointF]::new($innerRight, $top),
            [System.Drawing.PointF]::new($right, $top),
            [System.Drawing.PointF]::new($right, $bottom),
            [System.Drawing.PointF]::new($innerRight, $bottom),
            [System.Drawing.PointF]::new($innerRight, $shoulder),
            [System.Drawing.PointF]::new($center, $lowerValley),
            [System.Drawing.PointF]::new($innerLeft, $shoulder),
            [System.Drawing.PointF]::new($innerLeft, $bottom)
        )
        $shaftLeft = Get-Edge 11 $Size
        $shaftRight = Get-Edge 13 $Size
        $headLeft = Get-Edge 10 $Size
        $headRight = Get-Edge 14 $Size
        $headTop = Get-Edge 8 $Size
        $arrowCenter = [single](($shaftLeft + $shaftRight) / 2.0)
        $arrowPoints = [System.Drawing.PointF[]]@(
            [System.Drawing.PointF]::new($shaftLeft, $top),
            [System.Drawing.PointF]::new($shaftRight, $top),
            [System.Drawing.PointF]::new($shaftRight, $headTop),
            [System.Drawing.PointF]::new($headRight, $headTop),
            [System.Drawing.PointF]::new($arrowCenter, $bottom),
            [System.Drawing.PointF]::new($headLeft, $headTop),
            [System.Drawing.PointF]::new($shaftLeft, $headTop)
        )
        $mark = [System.Drawing.Drawing2D.GraphicsPath]::new()
        $mark.AddPolygon($mPoints)
        $mark.AddPolygon($arrowPoints)
        $white = [System.Drawing.SolidBrush]::new([System.Drawing.Color]::White)
        $g.FillPath($white, $mark)
    }
    catch {
        $bitmap.Dispose()
        throw
    }
    finally {
        foreach ($resource in @($white, $mark, $gradient, $tile, $g)) {
            if ($null -ne $resource) { $resource.Dispose() }
        }
    }
    return ,$bitmap
}

function Test-IconFile([string]$Path, [int[]]$ExpectedSizes) {
    $data = [System.IO.File]::ReadAllBytes($Path)
    $directoryEnd = 6 + 16 * $ExpectedSizes.Length
    if ($data.Length -lt $directoryEnd) { throw 'Truncated ICO directory.' }
    $reserved = [BitConverter]::ToUInt16($data, 0)
    $type = [BitConverter]::ToUInt16($data, 2)
    $count = [BitConverter]::ToUInt16($data, 4)
    if ($reserved -ne 0 -or $type -ne 1 -or $count -ne 7) { throw 'Invalid ICO header.' }
    Write-Host ('ICO header: reserved={0}, type={1}, count={2}, bytes={3}' -f $reserved, $type, $count, $data.Length)
    [long]$expectedOffset = $directoryEnd
    for ($i = 0; $i -lt $count; $i++) {
        $p = 6 + 16 * $i
        $width = [int]$data[$p]
        $height = [int]$data[$p + 1]
        if ($width -eq 0) { $width = 256 }
        if ($height -eq 0) { $height = 256 }
        $length = [BitConverter]::ToUInt32($data, $p + 8)
        $offset = [BitConverter]::ToUInt32($data, $p + 12)
        if ($width -ne $ExpectedSizes[$i] -or $height -ne $ExpectedSizes[$i]) { throw 'Unexpected frame dimensions.' }
        if ($data[$p + 2] -ne 0 -or $data[$p + 3] -ne 0 -or
            [BitConverter]::ToUInt16($data, $p + 4) -ne 1 -or
            [BitConverter]::ToUInt16($data, $p + 6) -ne 32) { throw 'Invalid ICO entry metadata.' }
        if ($length -lt 24 -or $offset -ne $expectedOffset -or
            ([long]$offset + [long]$length) -gt $data.LongLength) { throw 'Invalid frame size/offset.' }
        $signature = [BitConverter]::ToString($data, [int]$offset, 8)
        if ($signature -ne '89-50-4E-47-0D-0A-1A-0A') { throw 'Expected PNG frame.' }
        $pngStream = [System.IO.MemoryStream]::new($data, [int]$offset, [int]$length, $false)
        $decoded = $null
        try {
            $decoded = [System.Drawing.Image]::FromStream($pngStream)
            if ($decoded.Width -ne $width -or $decoded.Height -ne $height) { throw 'PNG dimensions differ from directory.' }
        }
        finally {
            if ($null -ne $decoded) { $decoded.Dispose() }
            $pngStream.Dispose()
        }
        # Decode each entry through a native HICON. Isolating the entry avoids
        # legacy .NET multi-frame selection treating the 256-byte sentinel as zero.
        $singleFrame = [byte[]]::new(22 + [int]$length)
        [Array]::Copy($data, 0, $singleFrame, 0, 6)
        $singleFrame[4] = 1
        $singleFrame[5] = 0
        [Array]::Copy($data, $p, $singleFrame, 6, 16)
        [Array]::Copy([BitConverter]::GetBytes([uint32]22), 0, $singleFrame, 18, 4)
        [Array]::Copy($data, [int]$offset, $singleFrame, 22, [int]$length)
        $icoStream = [System.IO.MemoryStream]::new($singleFrame, $false)
        $nativeIcon = $null
        $nativeBitmap = $null
        try {
            $nativeIcon = [System.Drawing.Icon]::new($icoStream, $width, $height)
            $nativeBitmap = [System.Drawing.Bitmap]::FromHicon($nativeIcon.Handle)
            if ($nativeBitmap.Width -ne $width -or $nativeBitmap.Height -ne $height) { throw 'Windows icon decoder selected an unexpected size.' }
        }
        finally {
            if ($null -ne $nativeBitmap) { $nativeBitmap.Dispose() }
            if ($null -ne $nativeIcon) { $nativeIcon.Dispose() }
            $icoStream.Dispose()
        }
        Write-Host ('  {0}x{1}: PNG, offset={2}, bytes={3}, end={4}; Windows decode OK' -f $width, $height, $offset, $length, ([long]$offset + $length))
        $expectedOffset = [long]$offset + $length
    }
    if ($expectedOffset -ne $data.LongLength) { throw 'Unexpected trailing data.' }
}

$sizes = [int[]]@(16, 24, 32, 48, 64, 128, 256)
$frames = @{}
$payloads = @{}
try {
    foreach ($size in $sizes) {
        $frames[$size] = New-IconFrame $size
        $png = [System.IO.MemoryStream]::new()
        try {
            $frames[$size].Save($png, [System.Drawing.Imaging.ImageFormat]::Png)
            $payloads[$size] = $png.ToArray()
        }
        finally { $png.Dispose() }
    }
    $ico = [System.IO.MemoryStream]::new()
    $writer = [System.IO.BinaryWriter]::new($ico)
    try {
        $writer.Write([uint16]0)
        $writer.Write([uint16]1)
        $writer.Write([uint16]$sizes.Length)
        [uint32]$offset = 6 + 16 * $sizes.Length
        foreach ($size in $sizes) {
            $dimension = $size
            if ($size -eq 256) { $dimension = 0 }
            $writer.Write([byte]$dimension)
            $writer.Write([byte]$dimension)
            $writer.Write([byte]0)
            $writer.Write([byte]0)
            $writer.Write([uint16]1)
            $writer.Write([uint16]32)
            $writer.Write([uint32]$payloads[$size].Length)
            $writer.Write([uint32]$offset)
            $offset += [uint32]$payloads[$size].Length
        }
        foreach ($size in $sizes) { $writer.Write([byte[]]$payloads[$size]) }
        $writer.Flush()
        $OutputPath = [System.IO.Path]::GetFullPath($OutputPath)
        [void][System.IO.Directory]::CreateDirectory([System.IO.Path]::GetDirectoryName($OutputPath))
        [System.IO.File]::WriteAllBytes($OutputPath, $ico.ToArray())
    }
    finally { $writer.Dispose(); $ico.Dispose() }
    Test-IconFile $OutputPath $sizes

    # Preview labels may use a font; the icon itself never uses text rendering.
    # All four frames are shown at actual size, without resampling.
    $preview = [System.Drawing.Bitmap]::new(584, 328, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $pg = $null
    $font = $null
    $ink = $null
    $format = $null
    try {
        $pg = [System.Drawing.Graphics]::FromImage($preview)
        $pg.Clear([System.Drawing.ColorTranslator]::FromHtml('#F3F5FA'))
        $font = [System.Drawing.Font]::new('Segoe UI', [single]11, [System.Drawing.FontStyle]::Regular, [System.Drawing.GraphicsUnit]::Pixel)
        $ink = [System.Drawing.SolidBrush]::new([System.Drawing.ColorTranslator]::FromHtml('#4B5268'))
        $format = [System.Drawing.StringFormat]::new()
        $format.Alignment = [System.Drawing.StringAlignment]::Center
        $previewSizes = @(16, 32, 48, 256)
        $centers = @(48, 128, 216, 416)
        for ($i = 0; $i -lt $previewSizes.Length; $i++) {
            $size = $previewSizes[$i]
            $x = [int]($centers[$i] - $size / 2)
            $y = [int](144 - $size / 2)
            $pg.DrawImageUnscaled($frames[$size], $x, $y)
            $labelRect = [System.Drawing.RectangleF]::new([single]($centers[$i] - 36), [single]292, [single]72, [single]22)
            $pg.DrawString(('{0} px' -f $size), $font, $ink, $labelRect, $format)
        }
        $PreviewPath = [System.IO.Path]::GetFullPath($PreviewPath)
        [void][System.IO.Directory]::CreateDirectory([System.IO.Path]::GetDirectoryName($PreviewPath))
        $preview.Save($PreviewPath, [System.Drawing.Imaging.ImageFormat]::Png)
    }
    finally {
        foreach ($resource in @($format, $ink, $font, $pg, $preview)) {
            if ($null -ne $resource) { $resource.Dispose() }
        }
    }
    Write-Host ('Icon: ' + $OutputPath)
    Write-Host ('Preview: ' + $PreviewPath)
}
finally {
    foreach ($frame in $frames.Values) { $frame.Dispose() }
}
