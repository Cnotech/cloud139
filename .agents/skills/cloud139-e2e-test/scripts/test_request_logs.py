"""隔离验证根目录查重和清理确认，不启动真实云盘命令。"""
import io
import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import request_logs


NAME = "cloud139-e2e-" + "a" * 32 + "-personal"
FIRST = [{"name": f"private-{n}", "type": "file"} for n in range(100)]


def page(number, items, total=101):
    return json.dumps({"path": "/", "page": number, "page_size": 100,
                       "total": total, "items": items}).encode()


class RootCheck(unittest.TestCase):
    def check(self, pages, expect, code):
        with tempfile.TemporaryDirectory() as directory:
            argv = ["request_logs.py", "check-root", "--bin", "cloud139", "--config", "test.toml",
                    "--directory", directory, "--case", "12.3", "--name", NAME, "--expect", expect]
            results = [subprocess.CompletedProcess([], int(data is None), data) for data in pages]
            with (patch("sys.argv", argv), patch("subprocess.run", side_effect=results) as run,
                  patch("sys.stdout", new_callable=io.StringIO) as output,
                  patch("sys.stderr", new_callable=io.StringIO) as errors):
                self.assertEqual(request_logs.main(), code)
                self.assertNotIn("private-", output.getvalue() + errors.getvalue())
                self.assertEqual(run.call_count, len(pages))
                for n, call in enumerate(run.call_args_list, 1):
                    cmd = call.args[0]
                    self.assertEqual(cmd[5:], ["ls", "--format", "json", "-p", str(n), "-s", "100", "/"])
                    self.assertEqual(call.kwargs["stdout"], subprocess.PIPE)
            records = list(Path(directory).glob("cmd-*/invocation.json"))
            self.assertEqual(len(records), len(pages))
            for path in records:
                raw = path.read_text(encoding="utf-8")
                self.assertEqual(json.loads(raw)["purpose"], "poll")
                self.assertNotIn("private-", raw)

    def test_last_page_decides_presence(self):
        pages = [page(1, FIRST), page(2, [{"name": NAME, "type": "folder"}])]
        self.check(pages, "absent", 1)
        self.check(pages, "present", 0)

    def test_absence_requires_complete_pages(self):
        self.check([page(1, [], 0)], "absent", 0)
        self.check([page(1, FIRST, 100)], "present", 1)
        self.check([page(1, FIRST), page(2, [{"name": "other", "type": "file"}])], "absent", 0)

    def test_inconsistent_or_failed_listing_is_unknown(self):
        for last in [None, b"invalid", page(2, []), page(2, [FIRST[0]]),
                     page(2, [], 100), page(2, [{"name": NAME, "type": "file"}])]:
            with self.subTest(last=last):
                self.check([page(1, FIRST), last], "absent", 2)


if __name__ == "__main__":
    unittest.main()
