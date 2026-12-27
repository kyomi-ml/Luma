# Windows Installer scales these bitmaps with the native dialog. Render the
# record at 3 pixels per dialog unit so the grooves stay sharp at high DPI.
[CmdletBinding()]
param([Parameter(Mandatory)] [string] $Work, [Parameter(Mandatory)] [string] $IconPath)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
if (!('Noctlume.Installer.RecordArt' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
namespace Noctlume.Installer {
    public static class RecordArt {
        static double Glow(double x) { return Math.Exp(-x * x); }

        // All channels have the same intensity. Each groove catches a different
        // amount of the two soft lights, in the same palette as the vinyl view.
        static double Record(double x, double y, double radius, double background) {
            double r = Math.Sqrt(x * x + y * y) / radius;
            if (r > 1) return background * (1 - 0.6 * Glow((r - 1) * 11));
            double a = Math.Atan2(y, x);
            double sheen = Math.Pow(Math.Abs(Math.Cos(a - 0.59)), 16)
                         + 0.5 * Math.Pow(Math.Abs(Math.Cos(a + 0.73)), 22);
            double rim = 0.55 + 0.45 * Math.Cos(a + 2.45);
            if (r > 0.994) return 50 + 192 * rim;
            if (r > 0.977) return 11 + 42 * sheen;
            if (r > 0.970) return 54 + 126 * sheen;
            if (r < 0.035) return r < 0.028 ? 13 : 62 + 135 * (1 - rim);
            if (r < 0.291) {
                double silver = 186 + 25 * Math.Sin(a - 0.15) - 46 * r + 34 * sheen;
                if (r > 0.276 || Math.Abs(r - 0.251) < 0.003) silver -= 52;
                return silver + 3 * Math.Sin(r * 930);
            }
            if (r < 0.31) return 13 + 19 * sheen;
            double groove = 0.5 + 0.5 * Math.Cos(r * 505);
            double level = 22 + 15 * rim + 101 * sheen;
            if (r < 0.39 || Math.Abs(r - 0.55) < 0.009 || Math.Abs(r - 0.72) < 0.009 ||
                Math.Abs(r - 0.86) < 0.008) return level * 0.59;
            return level * (0.63 + 0.37 * groove) + 10 * groove;
        }

        public static byte[] Draw(int width, int height, int stride, string mode) {
            byte[] data = new byte[height * stride];
            bool sidebar = mode == "dialog", banner = mode == "banner";
            for (int j = 0; j < height; j++) {
                double y = (j + 0.5) / 3;
                for (int i = 0; i < width; i++) {
                    double x = (i + 0.5) / 3;
                    double level;
                    if (sidebar) {
                        level = x >= 118 ? 255 : Record(x - 45, y - 215, 106,
                            13 + 30 * Glow((x + y - 18) / 80));
                    } else if (banner) {
                        level = 255 - 29 * Glow((x - 365) / 61);
                    } else {
                        double arc = y + x * 0.23 + 0.00072 * x * x;
                        double glow = Glow((arc - 177) / 39);
                        double baseLevel = 12 + 19 * Glow((arc - 13) / 37) + 27 * glow
                            + 10 * Glow((arc - 162) / 9) + 20 * Glow((arc - 161) / 0.8);
                        level = Record(x - 309, y - 46, 88, baseLevel);
                    }
                    int at = j * stride + i * 3;
                    data[at] = data[at + 1] = data[at + 2] = (byte)Math.Clamp(level, 0, 255);
                }
            }
            return data;
        }
    }
}
'@
}

function New-NoctlumeBitmap([string] $Kind, [int] $Height) {
    $width = 370 * 3
    $heightPx = $Height * 3
    $bitmap = [Drawing.Bitmap]::new($width, $heightPx, [Drawing.Imaging.PixelFormat]::Format24bppRgb)
    try {
        $pixels = $bitmap.LockBits([Drawing.Rectangle]::new(0,0,$width,$heightPx),
            [Drawing.Imaging.ImageLockMode]::WriteOnly, $bitmap.PixelFormat)
        try {
            $data = [Noctlume.Installer.RecordArt]::Draw($width, $heightPx, $pixels.Stride, $Kind)
            [Runtime.InteropServices.Marshal]::Copy($data, 0, $pixels.Scan0, $data.Length)
        } finally { $bitmap.UnlockBits($pixels) }
        $canvas = [Drawing.Graphics]::FromImage($bitmap)
        $logo = [Drawing.Image]::FromFile($IconPath)
        $font = [Drawing.Font]::new('Segoe UI Semibold', $(if ($Kind -eq 'dialog') { 43 } else { 64 }), [Drawing.GraphicsUnit]::Pixel)
        try {
            $canvas.InterpolationMode = [Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
            $canvas.TextRenderingHint = [Drawing.Text.TextRenderingHint]::AntiAliasGridFit
            switch ($Kind) {
                'hero' {
                    $canvas.DrawImage($logo, 56,60,120,120)
                    $canvas.DrawString('noctlume',$font,[Drawing.Brushes]::White,[Drawing.PointF]::new(193,72))
                }
                'banner' { $canvas.DrawImage($logo, 984,16,99,99) }
                'dialog' {
                    $canvas.DrawImage($logo, 108,99,138,138)
                    $size = $canvas.MeasureString('noctlume',$font)
                    $canvas.DrawString('noctlume',$font,[Drawing.Brushes]::White,[Drawing.PointF]::new((354-$size.Width)/2,247))
                }
            }
        } finally { $font.Dispose(); $canvas.Dispose(); $logo.Dispose() }
        $bitmap.Save((Join-Path $Work "$Kind.bmp"), [Drawing.Imaging.ImageFormat]::Bmp)
    } finally { $bitmap.Dispose() }
}
New-NoctlumeBitmap hero 80
New-NoctlumeBitmap banner 44
New-NoctlumeBitmap dialog 234
