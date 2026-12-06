import unittest

from compare_writer_footer_raster import CROP_HEIGHT, bands_in_points, same_geometry


def make_ppm(*boxes):
    width = 1190
    rgb = bytearray(b"\xff" * (width * CROP_HEIGHT * 3))
    for x0, y0, x1, y1 in boxes:
        for y in range(y0, y1 + 1):
            left = (y * width + x0) * 3
            rgb[left:left + (x1 - x0 + 1) * 3] = b"\x00\x51\x92" * (x1 - x0 + 1)
    return f"P6\n{width} {CROP_HEIGHT}\n255\n".encode() + rgb


class FooterRasterTests(unittest.TestCase):
    def test_rule_and_single_caption_bands(self):
        ppm = make_ppm((985, 55, 1042, 55), (160, 92, 1042, 94), (724, 124, 972, 148))
        self.assertEqual(bands_in_points(ppm), [
            [80, 741, 521, 742], [362, 757, 486, 769],
        ])

    def test_expected_ink_cannot_be_missing_shifted_or_split(self):
        rule, caption = (160, 92, 1042, 94), (724, 124, 972, 148)
        expected = bands_in_points(make_ppm(rule, caption))
        self.assertTrue(same_geometry(
            expected, bands_in_points(make_ppm(rule, (726, 124, 973, 148)))))
        for case in [(rule,), (caption,), (rule, (728, 124, 972, 148)),
                     (rule, (724, 124, 952, 139), (956, 155, 972, 170))]:
            with self.subTest(case=case):
                self.assertFalse(same_geometry(expected, bands_in_points(make_ppm(*case))))

    def test_rejects_a_truncated_raster(self):
        with self.assertRaisesRegex(ValueError, "incomplete footer raster"):
            bands_in_points(make_ppm()[:-1])


if __name__ == "__main__":
    unittest.main()
