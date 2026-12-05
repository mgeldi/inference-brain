"""Run the released Qwen4 conversion steps offline with the runtime's isolated interpreter."""
from pathlib import Path
import json
import runpy
import sys

root, first, stage, published = map(Path, sys.argv[1:])
sys.path[:0] = [str(root), str(root / "tools")]
from strata_control import qwen4_family


def run(tool, *args):
    script = root / "tools" / tool
    sys.argv = [str(script), *map(str, args)]
    try:
        runpy.run_path(str(script), run_name="__main__")
    except SystemExit as result:
        if result.code not in (0, None):
            raise


trunk = stage / "trunk.gguf"
run("qwen4_split_gguf.py", "--gguf", first, "--out", trunk)
run("iq_pack.py", "--gguf", trunk, "--out", stage / "pack", "--compat-bf16")
qwen4_family.write_uniform_profile(stage / "expert-profile.bin")

# The native index references byte offsets relative to the trunk on the command line.
# The converter also emits a diagnostic source path. Keep it valid after atomic publication.
report = stage / "pack/compat-bf16.json"
if report.is_file():
    contents = json.loads(report.read_text(encoding="utf-8"))
    contents["source"] = str(published / "trunk.gguf")
    report.write_text(json.dumps(contents, indent=1) + "\n", encoding="utf-8")
