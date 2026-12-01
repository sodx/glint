"""A W3C traceparent header links a request's run to the browser page that made it
(PROTOCOL.md §7.4).

    python3 -s -m unittest discover sdks/python/tests
"""

import os
import sys
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(__file__), ".."))

from glint._frameworks import trace_of  # noqa: E402

T = "4bf92f3577b34da6a3ce929d0e0e4736"


class TraceOf(unittest.TestCase):
    def test_trace_id_of_a_traceparent(self) -> None:
        self.assertEqual(trace_of(f"00-{T}-00f067aa0ba902b7-01"), T)
        self.assertEqual(trace_of(f" 00-{T.upper()}-00f067aa0ba902b7-00 "), T)

    def test_anything_else_is_none(self) -> None:
        for bad in [f"00-{'0' * 32}-00f067aa0ba902b7-01", f"00-{T}-00f067aa0ba902b7", "nonsense", None, 7]:
            self.assertIsNone(trace_of(bad), bad)


if __name__ == "__main__":
    unittest.main()
