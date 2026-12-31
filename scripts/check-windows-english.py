"""Flag Cyrillic words in the shipping Windows PE, outside compressed model data.

Inspect matches before translating. Model vocabulary, user transcripts, Unicode
path tests, comments and non-Windows frontends are not Windows UI strings.
"""
import re
import sys
from pathlib import Path

binary = Path(sys.argv[1]).read_bytes()
if binary[:2] != b"MZ":
    raise SystemExit("Expected a Windows executable")
if b"sefga/dictor-tinyasr" in binary or b"davuses/dictor-tinyasr-en" not in binary:
    raise SystemExit("Unexpected update repository")
# Native resources and Win32 wide literals may start at either byte alignment.
for encoding, offset in (("utf-8", 0), ("utf-16-le", 0), ("utf-16-le", 1)):
    decoded = binary[offset:].decode(encoding, errors="replace")
    matches = re.findall(r"[А-ЯЁа-яё]{4,}", decoded)
    if matches:
        raise SystemExit(f"Review {encoding} Cyrillic strings: {ascii(matches[:20])}")
print("Windows binary language and repository checks passed")
