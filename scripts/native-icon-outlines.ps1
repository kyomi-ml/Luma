# Windows build-time tooling. WPF expands round strokes, unifies overlaps,
# and flattens SVG arcs in design units. The player does not depend on WPF.
using namespace System.Windows
using namespace System.Windows.Media
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName PresentationCore
[System.Globalization.CultureInfo]::CurrentCulture = [System.Globalization.CultureInfo]::InvariantCulture

function Get-Outline($svg) {
    $shapes = [GeometryGroup]::new()
    $shapes.FillRule = 'Nonzero'
    $pen = [Pen]::new([Brushes]::White, [double]$svg.width)
    $pen.StartLineCap = $pen.EndLineCap = $pen.LineJoin = 'Round'
    $tolerance = $svg.size / 1200
    foreach ($shape in $svg.nodes) {
        $element = switch ($shape.tag) {
            path { [Geometry]::Parse($shape.d) }
            line { [LineGeometry]::new([Point]::new($shape.x1,$shape.y1), [Point]::new($shape.x2,$shape.y2)) }
            rect { [RectangleGeometry]::new([Rect]::new($shape.x,$shape.y,$shape.width,$shape.height), $shape.rx, $shape.rx) }
            circle { [EllipseGeometry]::new([Point]::new($shape.cx,$shape.cy), $shape.r, $shape.r) }
            ellipse { [EllipseGeometry]::new([Point]::new($shape.cx,$shape.cy), $shape.rx, $shape.ry) }
            default { throw "Unsupported element in $($svg.name)" }
        }
        if ($svg.fill) { $shapes.Children.Add($element.GetOutlinedPathGeometry($tolerance, 'Absolute')) }
        $shapes.Children.Add($element.GetWidenedPathGeometry($pen, $tolerance, 'Absolute'))
    }
    $geometry = $shapes.GetOutlinedPathGeometry($tolerance, 'Absolute').GetFlattenedPathGeometry($tolerance, 'Absolute')
    $rings = [System.Collections.Generic.List[double[]]]::new()
    foreach ($figure in $geometry.Figures) {
        $coords = [System.Collections.Generic.List[double]]::new()
        $coords.Add($figure.StartPoint.X)
        $coords.Add($figure.StartPoint.Y)
        foreach ($segment in $figure.Segments) {
            if ($segment -is [LineSegment]) {
                $coords.Add($segment.Point.X)
                $coords.Add($segment.Point.Y)
            } elseif ($segment -is [PolyLineSegment]) {
                foreach ($point in $segment.Points) {
                    $coords.Add($point.X)
                    $coords.Add($point.Y)
                }
            } else {
                throw "Unexpected curve in flattened outline of $($svg.name)"
            }
        }
        $rings.Add($coords.ToArray())
    }
    @{ name = $svg.name; size = $svg.size; rings = $rings }
}

$source = [Console]::In.ReadToEnd() | ConvertFrom-Json
$icons = foreach ($svg in $source) { Get-Outline $svg }
[Console]::Write(($icons | ConvertTo-Json -Depth 6 -Compress))
