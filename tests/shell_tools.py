"""Restricted-PATH shell fixtures without requiring Windows symlink privileges."""

import os
import shlex
from pathlib import Path


def link_tool(source, destination):
    if os.name != "nt":
        Path(destination).symlink_to(source)
        return
    # Git Bash executes the wrapper; the original binary retains its own DLL directory.
    Path(destination).write_text(
        "#!/bin/sh\nexec " + shlex.quote(Path(source).as_posix()) + ' "$@"\n',
        encoding="utf-8", newline="\n",
    )
