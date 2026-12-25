"""Draw the closing wordmark, once filled and once as outlines with control points."""

from pathlib import Path

from fontTools.pens.recordingPen import DecomposingRecordingPen
from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont

SITE = Path(__file__).resolve().parents[1] / "site"
SCALE = 0.2
MARGIN = 14


def outlines(text):
    font = instantiateVariableFont(TTFont(SITE / "fonts/epilogue.woff2"), {"wght": 600})
    glyphs, names = font.getGlyphSet(), font.getBestCmap()
    top = max(font["OS/2"].sCapHeight, font["OS/2"].sxHeight) * SCALE + MARGIN
    across, paths, corners, handles, arms = 0, [], [], [], []
    for letter in text:
        glyph = glyphs[names[ord(letter)]]
        place = (SCALE, 0, 0, -SCALE, MARGIN + across * SCALE, top)
        path, points = SVGPathPen(glyphs, lambda number: f"{number:.1f}".rstrip("0").rstrip(".")), DecomposingRecordingPen(glyphs)
        glyph.draw(TransformPen(path, place))
        glyph.draw(TransformPen(points, place))
        paths.append(path.getCommands())
        here = None
        for command, spots in points.value:
            if command == "qCurveTo":
                chain = [here, *spots]
                handles.extend(spots[:-1])
                arms.extend(zip(chain, chain[1:]))
            if spots:
                here = spots[-1]
                corners.append(here)
        across += glyph.width - 34
    return "".join(paths), corners, handles, arms, round(across * SCALE + 2 * MARGIN), round(top + MARGIN + 4)


def main():
    path, corners, handles, arms, width, height = outlines("TalosCI")
    frame = f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {height}" width="{width}" height="{height}">'
    (SITE / "wordmark.svg").write_text(f'{frame}<path fill="#0b0c0e" d="{path}"/></svg>\n')
    lines = "".join(f"M{a[0]:.1f} {a[1]:.1f}L{b[0]:.1f} {b[1]:.1f}" for a, b in arms)
    squares = "".join(f"M{x - 4:.1f} {y - 4:.1f}h8v8h-8z" for x, y in dict.fromkeys(corners))
    dots = "".join(f'<circle cx="{x:.1f}" cy="{y:.1f}" r="3"/>' for x, y in dict.fromkeys(handles))
    (SITE / "wordmark-drawn.svg").write_text(
        f'{frame}<path fill="none" stroke="#fff" stroke-opacity=".45" d="{lines}"/>'
        f'<path fill="none" stroke="#fff" stroke-width="2" d="{path}"/>'
        f'<g fill="#1f2de6" stroke="#fff" stroke-width="1.5">{dots}<path d="{squares}"/></g></svg>\n'
    )


if __name__ == "__main__":
    main()
