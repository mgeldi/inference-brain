"""Keep the public source tree separate from machine state and research artifacts."""
from pathlib import Path
import re
import subprocess
import tomllib
import unittest

ROOT = Path(__file__).resolve().parents[1]


def repository_paths():
    output = subprocess.check_output(
        ["git", "ls-files", "--cached", "--others", "--exclude-standard", "-z"],
        cwd=ROOT,
    )
    return [Path(name) for name in output.decode().split("\0") if name]


def recipe_files():
    """The example recipe files the repository ships, in name order."""
    return sorted((ROOT / "recipes").glob("*.toml"))


def measured_files():
    """The measured tuning recipes the repository ships, in name order."""
    return sorted((ROOT / "pairs" / "measured").glob("*.toml"))


def recipe_texts(path: Path):
    """Every string a recipe file states: the values of its tables, and its own text, comments
    included. Nothing of a machine may hide in a comment."""
    data = tomllib.loads(path.read_text(encoding="utf-8"))
    stack = [data]
    while stack:
        value = stack.pop()
        if isinstance(value, dict):
            stack.extend(value.values())
        elif isinstance(value, list):
            stack.extend(value)
        elif isinstance(value, str):
            yield value
    yield path.read_text(encoding="utf-8")


class RepositoryBoundaryTests(unittest.TestCase):
    def test_machine_state_research_and_weights_are_not_versioned(self):
        forbidden_roots = {
            "research", "experiments", "benchmark-results", "artifacts", "models",
            "runtimes", "logs", "snapshots", ".projectatlas", ".claude", ".codex",
            ".agents", ".venv", "target",
        }
        forbidden_suffixes = {".gguf", ".ninfer", ".safetensors", ".ftw", ".state"}
        offenders = []
        for path in repository_paths():
            if (path.parts[0] in forbidden_roots or
                    path.parts[:2] in {("docs", "research"), ("docs", "plans")} or
                    path.suffix in forbidden_suffixes or
                    path.name == "inference-brain.local.toml" or
                    path.name == "Soul.md" or
                    (path.name.startswith(".env") and path.name != ".env.example")):
                offenders.append(str(path))
        self.assertEqual(offenders, [])

    def test_obsolete_product_namespace_is_absent(self):
        old = "her" + "mes"
        offenders = []
        for relative in repository_paths():
            try:
                content = (ROOT / relative).read_text()
            except (UnicodeDecodeError, OSError):
                continue
            # The React Hooks linter depends on Meta's JavaScript parser and its AST types.
            # Exclude only those two upstream npm keys, retaining the scan of the lockfile.
            if relative == Path("desktop/ui/pnpm-lock.yaml"):
                content = re.sub(
                    rf"(?m)^( +){old}-(parser|estree)(?=@[0-9]|: [0-9])",
                    r"\1upstream-\2", content,
                )
            # The bare predecessor word covers every compound marker
            # (kebab, title, upper and header forms), in any case.
            if old in content.lower():
                offenders.append(str(relative))
        self.assertEqual(offenders, [])


class TuningRecipeContentTests(unittest.TestCase):
    """The rules a tuning recipe file of *this repository* obeys: it is public data about a
    public model, with its provenance stated, and nothing of any machine in it. `recipes/*.toml`
    ships the examples of the format and stays examples only; `pairs/measured/*.toml` ships the
    measured candidates, marked `measured`. `src/product/recipes/tuning` is the loader that reads
    the same files at runtime; these checks are the narrower rules that hold of the committed
    files, where a private name, a path and an unmarked number have no place at all. A shipped
    recipe that breaks one of them is a privacy leak waiting for a copy, so the whole text is
    read, comments included.

    The shapes below are the ones the Rust loader refuses too; it is the code of record, and this
    file is the guard on the repository's own data."""

    REPOSITORY = re.compile(r"[A-Za-z0-9._-]+/[A-Za-z0-9._-]+\Z")
    KEY = re.compile(r"[A-Za-z0-9._-]+\Z")

    @classmethod
    def repo_path(cls, value):
        """A file inside a repository: keys joined by `/`, none of them only dots."""
        parts = value.split("/")
        return all(cls.KEY.match(part) and part.strip(".") for part in parts)
    DATE = re.compile(r"\d{4}-\d{2}-\d{2}\Z")
    # A private place, in the shapes it takes: a mail address, a URL, a host, an internal domain.
    PRIVATE = ("@", "://", "www.", ".local", ".internal", ".corp", ".lan", "localhost")
    # A file of a machine, in the shapes it takes.
    PATHS = ("/home/", "/mnt/", "/media/", "/opt/", "/root/", "/srv/", "/tmp/", "/var/",
             "/users/", "/private/")
    DRIVE = re.compile(r"[a-z]:[\\/]")

    def loaded(self):
        files = recipe_files()
        self.assertGreaterEqual(len(files), 2, "recipes/ ships the example files of the format")
        return [(path, tomllib.loads(path.read_text(encoding="utf-8"))) for path in files]

    def shipped_measurements(self):
        files = measured_files()
        self.assertGreaterEqual(
            len(files), 5, "pairs/measured/ ships the measured candidates"
        )
        return [(path, tomllib.loads(path.read_text(encoding="utf-8"))) for path in files]

    def all_shipped(self):
        """Both directories: every rule that holds of a shipped tuning recipe, example or measured."""
        return self.loaded() + self.shipped_measurements()

    def test_a_shipped_recipe_is_an_example_named_for_its_id(self):
        # `recipes/` stays examples only: an example is marked, says so in words, and names itself.
        seen = []
        for path, data in self.loaded():
            self.assertEqual(data["id"], path.stem, f"{path.name}: the file is named for its id")
            self.assertEqual(
                data.get("status"), "example", f"{path.name}: a shipped recipe is an example"
            )
            self.assertIn(
                "example",
                data.get("summary", "").lower(),
                f"{path.name}: the file says in words that it is an example",
            )
            seen.append(data["id"])
        self.assertEqual(len(seen), len(set(seen)), "a recipe id is used once")

    def test_a_shipped_measurement_is_a_measurement_and_says_so(self):
        # `pairs/measured/` ships the measured candidates: marked `measured`, saying so in words.
        # A measurement names the rig and the build, so its file is named for the candidate, the
        # card and the engine, not for its id; the id carries the `measured-` prefix the status words.
        seen = []
        for path, data in self.shipped_measurements():
            self.assertEqual(
                data.get("status"), "measured", f"{path.name}: a shipped measurement is measured"
            )
            self.assertTrue(
                data["id"].startswith("measured-"),
                f"{path.name}: the id of a shipped measurement starts with `measured-`",
            )
            candidate = path.stem.split("-rtx5090")[0]
            self.assertIn(
                f"measured-{candidate}", data["id"], f"{path.name}: the id names the file's candidate"
            )
            self.assertIn(
                "measured",
                data.get("summary", "").lower(),
                f"{path.name}: the file says in words that it is a measurement",
            )
            seen.append(data["id"])
        self.assertEqual(len(seen), len(set(seen)), "a measurement id is used once")
        for _, recipe_data in self.loaded():
            self.assertNotIn(
                recipe_data["id"], seen, "an example does not reuse a measurement's id"
            )

    def test_a_shipped_recipe_names_a_public_model_and_a_file_in_it(self):
        for path, data in self.all_shipped():
            model, engine = data["model"], data["engine"]
            self.assertIsNotNone(
                self.REPOSITORY.match(model["repo"]), f"{path.name}: repo is not `owner/name`"
            )
            for label, value in (("engine.backend", engine["backend"]), ("engine.build", engine["build"])):
                self.assertIsNotNone(self.KEY.match(value), f"{path.name}: {label} is not a key")
            # A file in a folder of its repository, as a candidate may name it; never a machine path.
            self.assertTrue(self.repo_path(model["file"]), f"{path.name}: model.file is not a repository path")
            self.assertTrue(data.get("knobs"), f"{path.name}: a recipe states values")

    def test_a_shipped_recipe_states_where_its_numbers_came_from(self):
        for path, data in self.all_shipped():
            provenance = data.get("provenance")
            self.assertIsNotNone(provenance, f"{path.name}: no provenance table")
            for field in ("measured_on", "hardware", "backend_revision", "method"):
                self.assertTrue(
                    provenance.get(field, "").strip(), f"{path.name}: provenance {field} is empty"
                )
            self.assertIsNotNone(
                self.DATE.match(provenance["measured_on"]),
                f"{path.name}: measured_on is not YYYY-MM-DD",
            )
            self.assertGreater(provenance["vram_mib"], 0, f"{path.name}: vram_mib must be positive")

    def test_a_shipped_recipe_holds_no_path_host_or_account(self):
        for path, _ in self.all_shipped():
            for text in recipe_texts(path):
                lowered = text.lower()
                for needle in self.PRIVATE:
                    self.assertNotIn(needle, lowered, f"{path.name}: {needle} in {text!r}")
                for needle in self.PATHS:
                    self.assertNotIn(needle, lowered, f"{path.name}: {needle} in {text!r}")
                self.assertIsNone(self.DRIVE.search(lowered), f"{path.name}: a drive in {text!r}")
                for prefix in ("/", "~", ".", "\\"):
                    self.assertFalse(
                        lowered.startswith(prefix), f"{path.name}: {text!r} starts with {prefix}"
                    )

    def test_a_shipped_requirement_mark_has_a_reason_and_shows_the_fallback(self):
        for path, data in self.all_shipped():
            for need in data.get("requires", []):
                self.assertIsNotNone(
                    self.KEY.match(need["build"]), f"{path.name}: build is not a key"
                )
                self.assertTrue(
                    need.get("reason", "").strip(), f"{path.name}: a mark states no reason"
                )
                self.assertTrue(
                    need.get("upstream_fallback"),
                    f"{path.name}: a shipped mark shows the upstream fallback",
                )


class PairCandidateContentTests(unittest.TestCase):
    """The rules `pairs/candidates.toml` of *this repository* obeys: public data about public models
    (the hub's own repository, file, size, SHA-256 and licence, and the GGUF header's figures), a
    bare file name, a digest in the shape the download verifies, and nothing of any machine in it.
    `src/product/pairs` is the loader that reads the same file at runtime (and a machine's own
    candidates beside it); these are the narrower rules that hold of the committed file, where a
    private name and a path have no place at all, so the whole text is read, comments included.

    `scripts/check-pair-candidates.py` compares the figures with the hub; it needs the network and
    is not part of the gate."""

    REPOSITORY = TuningRecipeContentTests.REPOSITORY
    KEY = TuningRecipeContentTests.KEY
    DIGEST = re.compile(r"[0-9a-f]{64}\Z")
    PRIVATE = TuningRecipeContentTests.PRIVATE
    PATHS = TuningRecipeContentTests.PATHS
    DRIVE = TuningRecipeContentTests.DRIVE
    PATH = ROOT / "pairs" / "candidates.toml"

    def candidates(self):
        data = tomllib.loads(self.PATH.read_text(encoding="utf-8"))
        self.assertEqual(data.get("schema"), 1)
        self.assertTrue(data.get("candidate"), "pairs/candidates.toml lists candidates")
        return data["candidate"]

    def test_an_id_is_used_once_and_a_model_file_is_listed_once_per_engine(self):
        candidates = self.candidates()
        ids = [candidate["id"] for candidate in candidates]
        self.assertEqual(len(ids), len(set(ids)), "a candidate id is used once")
        models = [
            (candidate["model"]["repo"], candidate["model"]["file"], candidate["backend"])
            for candidate in candidates
        ]
        self.assertEqual(len(models), len(set(models)), "a model file is listed once per engine")
        for candidate in candidates:
            self.assertIsNotNone(self.KEY.match(candidate["id"]), f"{candidate['id']}: not a key")

    # The engines that read a Hugging Face model folder (`Offer::is_folder`) name its weights file;
    # Edge0's released folder is named by its experts file.
    FOLDER_ENGINES = ("vllm", "freetoken")
    RELEASED_FOLDER_ENGINES = ("edge0",)
    # Basalt reads one file of its own, a pack that holds the whole model.
    PACK_ENGINES = ("basalt",)

    def test_a_candidate_names_a_public_model_and_a_gguf_file_in_it(self):
        for candidate in self.candidates():
            model = candidate["model"]
            name = candidate["id"]
            self.assertIsNotNone(
                self.REPOSITORY.match(model["repo"]), f"{name}: repo is not `owner/name`"
            )
            self.assertTrue(TuningRecipeContentTests.repo_path(model["file"]), f"{name}: file is not a repository path")
            ending = (
                ".safetensors"
                if candidate["backend"] in self.FOLDER_ENGINES
                else ".bin"
                if candidate["backend"] in self.RELEASED_FOLDER_ENGINES
                else ".strata"
                if candidate["backend"] == "strata" and model["repo"] == "strata-engine/Qwen4-35B-A3B-Strata"
                else ".basalt"
                if candidate["backend"] in self.PACK_ENGINES
                else ".gguf"
            )
            self.assertTrue(model["file"].endswith(ending), f"{name}: file is not a {ending} file")
            self.assertTrue(model.get("licence", "").strip(), f"{name}: licence is empty")

    def test_a_candidate_states_the_digest_and_size_one_button_needs(self):
        for candidate in self.candidates():
            model = candidate["model"]
            name = candidate["id"]
            self.assertIsNotNone(
                self.DIGEST.match(model.get("sha256", "")),
                f"{name}: sha256 is not 64 lowercase hexadecimal digits",
            )
            self.assertIsInstance(model.get("size_bytes"), int, f"{name}: size_bytes is missing")
            self.assertGreater(model["size_bytes"], 0, f"{name}: size_bytes must be positive")

    def test_a_candidate_says_what_it_is_in_both_languages(self):
        for candidate in self.candidates():
            for key in ("label", "summary", "summary_de"):
                self.assertTrue(
                    candidate.get(key, "").strip(), f"{candidate['id']}: {key} is empty"
                )
            self.assertLessEqual(len(candidate["summary"]), 240, f"{candidate['id']}: summary")
            self.assertLessEqual(len(candidate["summary_de"]), 240, f"{candidate['id']}: summary_de")

    def test_the_file_holds_no_path_host_or_account(self):
        # Every value, then the text with its comments: nothing of a machine may hide in either.
        for text in recipe_texts(self.PATH):
            lowered = text.lower()
            for needle in self.PRIVATE:
                self.assertNotIn(needle, lowered, f"{needle} in {text[:80]!r}")
            for needle in self.PATHS:
                self.assertNotIn(needle, lowered, f"{needle} in {text[:80]!r}")
            self.assertIsNone(self.DRIVE.search(lowered), f"a drive in {text[:80]!r}")
        for candidate in self.candidates():
            for key, value in candidate["model"].items():
                if isinstance(value, str):
                    for prefix in ("/", "~", ".", "\\"):
                        self.assertFalse(
                            value.startswith(prefix),
                            f"{candidate['id']}: model.{key} starts with {prefix}",
                        )


if __name__ == "__main__":
    unittest.main()
