"""Fetch the engine program of one model family with the installed Strata's own updater (embedded).

The updater reads Strata's signed feed, checks the package and starts it once; the last line printed
is its reason when there is none.
"""
import argparse
import sys

sys.path.insert(0, sys.argv[1])
from strata_cli import update_cmd
from strata_control import engine_component, shape_engine

folder = engine_component.components_dir()
folder.mkdir(parents=True, exist_ok=True)
source = update_cmd._feed_source(argparse.Namespace(feed=None), folder)
if shape_engine.ensure(sys.argv[2], source, emit=lambda line: print(line, flush=True)) is None:
    sys.exit(1)
