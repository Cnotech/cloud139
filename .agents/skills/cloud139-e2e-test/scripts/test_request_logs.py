"""隔离验证根目录核对和回收结果归档，不启动真实云盘命令。"""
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


class RemovalEvidence(unittest.TestCase):
    def capture(self, case, command, stdout, code=0):
        with tempfile.TemporaryDirectory() as directory:
            argv = ["request_logs.py", "run", "--bin", "cloud139", "--config", "test.toml",
                    "--directory", directory, "--case", case, "--", *command]
            result = subprocess.CompletedProcess([], code, stdout)
            with (patch("sys.argv", argv), patch("subprocess.run", return_value=result) as run,
                  patch("sys.stdout", io.TextIOWrapper(io.BytesIO())) as output):
                self.assertEqual(request_logs.main(), code)
                self.assertEqual(run.call_count, 1)
                stream = subprocess.PIPE if stdout is not None else None
                self.assertEqual(run.call_args.kwargs, {"stdout": stream})
                self.assertEqual(output.buffer.getvalue(), stdout or b"")
            record, = Path(directory).glob("cmd-*/invocation.json")
            record.with_name("cli.log").touch()
            with (patch("sys.argv", ["request_logs.py", "analyze", "--directory", directory]),
                  patch("sys.stdout", new_callable=io.StringIO)):
                self.assertEqual(request_logs.main(), 0)
            report = json.loads((Path(directory) / "analysis.json").read_text(encoding="utf-8"))
            return report["invocations"][0], [f["kind"] for f in report["findings"]]

    def test_success_line_is_forwarded_and_archived(self):
        for case, args in [("10.2", ["rm", "/files/a.txt"]), ("10.9", ["rm", "-r", "-y", "/empty"]),
                           ("10.12", ["rm", "-r", "--yes", "/tree"])]:
            with self.subTest(case=case):
                line = f"已移入回收站  {args[-1]}"
                ending = "\r\n" if case == "10.9" else "\n"
                record, findings = self.capture(case, args, (line + ending).encode())
                self.assertEqual(record["rm_stdout"], line)
                self.assertEqual(findings, [])

    def test_missing_or_wrong_output_is_flagged_without_archiving_it(self):
        for stdout, issue in [(b"", "missing_rm_stdout"),
                              ("已移入回收站  /wrong\n".encode(), "unexpected_rm_stdout"),
                              ("已移入回收站  /file\nextra\n".encode(), "unexpected_rm_stdout")]:
            with self.subTest(stdout=stdout):
                record, findings = self.capture("10.2", ["rm", "/file"], stdout)
                self.assertNotIn("rm_stdout", record)
                self.assertNotIn("wrong", str(record))
                self.assertNotIn("extra", str(record))
                self.assertEqual(findings, [issue])

    def test_failed_removal_keeps_exit_code(self):
        record, findings = self.capture("10.2", ["rm", "/file"], b"", code=1)
        self.assertEqual(record["exit"], 1)
        self.assertEqual(findings, ["unexpected_exit", "missing_rm_stdout"])

    def test_other_commands_inherit_stdout(self):
        for case, args in [("10.1", ["rm", "/file"]), ("10.2", ["ls", "/files"]),
                           ("1.2", ["login", "qrcode"])]:
            record, findings = self.capture(case, args, None)
            self.assertNotIn("rm_stdout", record)
            self.assertEqual(findings, [])


if __name__ == "__main__":
    unittest.main()
