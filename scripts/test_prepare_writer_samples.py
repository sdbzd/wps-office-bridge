"""Test that transport fallback does not relax sample verification."""

from hashlib import sha256
from pathlib import Path
from subprocess import CompletedProcess
from tempfile import TemporaryDirectory
from unittest import TestCase
from unittest.mock import patch

import prepare_writer_samples as samples


class DownloadFallback(TestCase):
    url = "https://example.invalid/document.wps"
    command = ["first-curl", "--proto", "=https", "--proto-redir", "=https"]

    @staticmethod
    def response(code, error=""):
        return CompletedProcess([], code, "", error)

    def test_timeout_switches_only_transport(self):
        with patch("builtins.print"), patch.object(
            samples.subprocess, "run", side_effect=[self.response(28, "timeout"), self.response(0)]
        ) as runner:
            result = samples.download(self.command, self.url, "second-curl", runner)
        self.assertEqual(result.returncode, 0)
        self.assertEqual(
            runner.call_args.args[0],
            ["second-curl", *self.command[1:], "--http1.1", "--", self.url],
        )
        self.assertNotIn("--insecure", runner.call_args.args[0])

    def test_certificate_and_http_errors_do_not_switch(self):
        for code in (22, 60):
            with self.subTest(code=code), patch.object(
                samples.subprocess, "run", return_value=self.response(code, "rejected request")
            ) as runner:
                self.assertEqual(
                    samples.download(self.command, self.url, "second-curl", runner).returncode,
                    code,
                )
                runner.assert_called_once()

    def test_alternate_data_must_match_sha(self):
        def write_other_bytes(command, url, fallback):
            Path(command[command.index("--output") + 1]).write_bytes(b"not the pinned bytes")
            self.assertEqual(fallback, "second-curl")
            return self.response(0)

        sample = ("fundamentals.wps", sha256(b"pinned").hexdigest(), self.url, None)
        with TemporaryDirectory() as directory, patch.object(
            samples, "download", side_effect=write_other_bytes
        ):
            root = Path(directory)
            self.assertEqual(
                samples.prepare(sample, root, False, "first-curl", "second-curl"),
                (sample[0], "downloaded SHA-256 did not match the manifest"),
            )
            self.assertFalse((root / sample[0]).exists())
