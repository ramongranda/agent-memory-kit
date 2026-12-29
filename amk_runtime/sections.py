"""Select bounded Markdown excerpts and explicit wikilinks from legacy notes."""

import hashlib
import re
from pathlib import PurePosixPath


def sections(content):
    lines = content.splitlines()
    start = 0
    if lines and lines[0] == "---":
        start = next(
            (i + 1 for i, line in enumerate(lines[1:], 1) if line == "---"), len(lines)
        )
    title = "Introduction"
    first = start
    fenced = False
    for i in range(start, len(lines) + 1):
        line = lines[i] if i < len(lines) else ""
        heading = re.match(r"^#{1,6}\s+(.+)$", line) if not fenced else None
        if heading or i == len(lines):
            while first < i and not lines[first].strip():
                first += 1
            body = "\n".join(lines[first:i]).rstrip()
            if body:
                yield title, first + 1, body
            if heading:
                title = heading[1]
                first = i + 1
        if line.startswith(("```", "~~~")):
            fenced = not fenced


def passage(note, query, require_overlap=False):
    words = {w.casefold() for w in re.findall(r"\w+", query) if len(w) > 2}
    best = None
    for heading, start, body in sections(note):
        for offset, line in enumerate(body.splitlines()):
            if not line.strip():
                continue
            terms = set(re.findall(r"\w+", (heading + " " + line).casefold()))
            score = len(words & terms)
            if best is None or score > best[0]:
                best = (
                    score,
                    dict(section=heading, line=start + offset, text=line[:340]),
                )
    return best[1] if best and (best[0] or not require_overlap) else None


def reference(path):
    return "note-" + hashlib.sha256(path.encode()).hexdigest()[:20]


def neighbours(content, origin, allowed):
    """Resolve explicit vault-relative, sibling, or unique short wikilinks."""
    links = set()
    for match in re.findall(r"\[\[([^\]\n]+)\]\]", content):
        name = match.split("|")[0].split("#")[0].strip()
        dest = PurePosixPath(name)
        if not name or dest.is_absolute() or ".." in dest.parts:
            continue
        target = name if name.endswith(".md") else name + ".md"
        sibling = str(PurePosixPath(origin).parent / target)
        if sibling in allowed:
            links.add(sibling)
        elif target in allowed:
            links.add(target)
        elif "/" not in target:
            matches = [
                p
                for p in allowed
                if PurePosixPath(p).name.casefold() == target.casefold()
            ]
            if len(matches) == 1:
                links.add(matches[0])
    return sorted(links)
