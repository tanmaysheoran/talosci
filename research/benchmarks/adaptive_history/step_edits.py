"""Controlled STEP revisions: a moved point, a different entity order and renumbered entities."""

import re

DEFINITION = re.compile(rb"(?m)^#(\d+)\s*=")
REFERENCE = re.compile(rb"#(\d+)")
POINT = re.compile(rb"CARTESIAN_POINT\s*\(\s*'[^']*'\s*,\s*\(\s*-?\d+\.(?=\d)")


def move_point(data):
    """Change the first decimal of one coordinate near the middle of the file."""
    at = POINT.search(data, len(data) // 2).end()
    digit = b"0123456789"[(data[at] - ord("0") + 1) % 10]
    return data[:at] + bytes([digit]) + data[at + 1 :]


def swap_halves(data):
    """Write the second half of the entities before the first."""
    starts = [match.start() for match in DEFINITION.finditer(data)]
    first, middle, end = starts[0], starts[len(starts) // 2], data.rindex(b"ENDSEC;")
    return data[:first] + data[middle:end] + data[first:middle] + data[end:]


def insert_entity(data):
    """Add one entity a tenth of the way in and give every higher number the next one."""
    match = DEFINITION.search(data, len(data) // 10)
    at, first = match.start(), int(match[1])

    def renumber(reference):
        number = int(reference[1])
        return b"#%d" % (number + (number >= first))

    point = b"#%d = CARTESIAN_POINT ( 'NONE', ( 1.25, 2.5, 3.75 ) ) ;\n" % first
    return REFERENCE.sub(renumber, data[:at]) + point + REFERENCE.sub(renumber, data[at:])


EDITS = {"local-edit": move_point, "reordered": swap_halves, "renumbered": insert_entity}


def history(data):
    """The baseline and every later revision, each made from the one before it."""
    yield "baseline", data
    yield "byte-identical-no-op", data
    for label, edit in EDITS.items():
        data = edit(data)
        yield label, data
