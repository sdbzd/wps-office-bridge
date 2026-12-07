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

    def test_connect_failure_uses_alternate_with_verification(self):
        with patch("builtins.print"), patch.object(
            samples.subprocess, "run", side_effect=[self.response(7, "connect failed"), self.response(0)]
        ) as runner:
            self.assertEqual(samples.download(self.command, self.url, "second-curl", runner).returncode, 0)
        self.assertEqual(runner.call_count, 2)
        for call in runner.call_args_list:
            self.assertNotIn("--insecure", call.args[0])
            self.assertIn("=https", call.args[0])

    def test_transient_failure_retries_only_affected_sample(self):
        sample = ("fundamentals.wps", sha256(b"pinned").hexdigest(), self.url, None)
        calls = []

        def fetch(command, url, fallback):
            staged = Path(command[command.index("--output") + 1])
            self.assertFalse(staged.exists())
            calls.append(staged)
            if len(calls) == 1:
                staged.write_bytes(b"partial")
                return self.response(35, "primary: connection reset; alternate: connection reset")
            staged.write_bytes(b"pinned")
            return self.response(0)

        with TemporaryDirectory() as directory, patch.object(
            samples, "download", side_effect=fetch
        ), patch.object(samples.time, "sleep") as sleeper:
            root = Path(directory)
            self.assertEqual(samples.prepare(sample, root, False, "first-curl", "second-curl"), (sample[0], None))
            self.assertEqual((root / sample[0]).read_bytes(), b"pinned")
            self.assertEqual(samples.prepare(sample, root, False, "first-curl", "second-curl"), (sample[0], None))
            sleeper.assert_called_once_with(2)
        self.assertEqual(len(calls), 2)

    def test_later_certificate_error_does_not_retry_previous_tls_reset(self):
        sample = ("fundamentals.wps", sha256(b"pinned").hexdigest(), self.url, None)
        with TemporaryDirectory() as directory, patch.object(
            samples, "download", return_value=self.response(60, "primary: connection reset; alternate: certificate error")
        ) as runner, patch.object(samples.time, "sleep") as sleeper:
            root = Path(directory)
            self.assertIn("certificate error", samples.prepare(sample, root, False, "first-curl", "second-curl")[1])
            self.assertFalse((root / sample[0]).exists())
            sleeper.assert_not_called()
        runner.assert_called_once()

    def test_second_transfer_failure_stays_failed(self):
        sample = ("fundamentals.wps", sha256(b"pinned").hexdigest(), self.url, None)
        response = self.response(35, "connection reset")
        with TemporaryDirectory() as directory, patch.object(
            samples, "download", return_value=response
        ) as runner, patch.object(samples.time, "sleep") as sleeper:
            root = Path(directory)
            self.assertIn("download failed", samples.prepare(sample, root, False, "first-curl", "second-curl")[1])
            self.assertFalse((root / sample[0]).exists())
            sleeper.assert_called_once_with(2)
        self.assertEqual(runner.call_count, 2)
