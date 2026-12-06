from contextlib import redirect_stderr
import io
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from compare_writer_toc_pdf import compare, main, parse_pages


class TocPdfRegression(unittest.TestCase):
    def test_spaces_and_leaders_are_not_text_changes(self):
        base = parse_pages("目 录\n第一章 测试 ... 1\nI\f第二章 尾声....24\nII\fIII\fIV\f")
        variant = parse_pages("目录\n第一章测试........1\nI\f第二章尾声..... 24\nII\fIII\fIV\f")
        out = compare(base, variant)
        self.assertTrue(out["match"])
        self.assertEqual(out["reference_entries_per_page"], [1, 1, 0, 0])

    def test_wrong_number_instruction_and_reflow_fail(self):
        base = parse_pages("首章...1\f末章...10\f\f\f")
        for case, page in [
            ("首章...11\f末章...10\f\f\f", 2),
            ("首章...1\nPAGEREF _Toc001\f末章...10\f\f\f", 2),
            ("首章...1\n末章...10\f\f\f\f", 2),
            ("首章...1\f末章...10\n额外...11\f\f\f", 3),
            ("首章...1\f\f\f\f", 3),
        ]:
            with self.subTest(case=case):
                out = compare(base, parse_pages(case))
                self.assertFalse(out["match"])
                self.assertEqual(out["first_differing_page"], page)

    def test_truncated_or_unpaginated_extraction_is_not_a_pass(self):
        for raw in ("", "第一章...1\f", "a\fb\fc\fd"):
            with self.subTest(raw=raw):
                with self.assertRaises(ValueError):
                    parse_pages(raw)

    def test_changed_reference_never_starts_the_pdf_tool(self):
        with tempfile.TemporaryDirectory() as d:
            path = Path(d) / "reference.pdf"
            path.write_bytes(b"not the checked official PDF")
            with patch("compare_writer_toc_pdf.subprocess.run") as child:
                with redirect_stderr(io.StringIO()) as err:
                    self.assertEqual(main([str(path), str(path)]), 2)
            self.assertIn("SHA-256", err.getvalue())
            child.assert_not_called()
