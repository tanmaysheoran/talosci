import subprocess
import unittest
from contextlib import chdir
from pathlib import Path
from tempfile import TemporaryDirectory

from inventory import sources


class WorkingTreeInventory(unittest.TestCase):
    def test_unstaged_file_move(self):
        with TemporaryDirectory() as directory, chdir(directory):
            subprocess.run(["git", "init", "--quiet"], check=True)
            Path("old.py").touch()
            subprocess.run(["git", "add", "old.py"], check=True)
            Path("old.py").rename("new.py")
            self.assertEqual(sources(), ["new.py"])
