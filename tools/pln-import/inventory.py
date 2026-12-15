"""Read the record inventory of a local PLN with a compatible ROF layout."""

import argparse
import collections
import json
import uuid
from pathlib import Path

from convert import CLASSES, MARK
from rof import check, records


def inventory(path):
    check(0 < path.stat().st_size <= 128 << 20, "Expected a local PLN of up to 128 MiB")
    counts = collections.Counter(v[:16] for _, v in records(path.read_bytes()))
    known = {CLASSES[cls]: n for cls, n in counts.items() if CLASSES.get(cls) in MARK}
    return dict(
        records=sum(counts.values()),
        class_count=len(counts),
        candidate_elements=known,
        classes=[
            dict(guid=str(uuid.UUID(bytes_le=cls)), role=CLASSES.get(cls), records=n)
            for cls, n in counts.most_common()
        ],
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pln", type=Path)
    try:
        print(json.dumps(inventory(parser.parse_args().pln), indent=2))
    except (ValueError, OSError, IndexError, StopIteration, RuntimeError) as err:
        raise SystemExit("Cannot read this layout: " + str(err))
