import io
import unittest
from contextlib import redirect_stdout

import run_sync


class NightlySyncTest(unittest.TestCase):
    def test_every_open_order_is_reserved_once(self):
        out = io.StringIO()
        with redirect_stdout(out):
            run_sync.main()
        self.assertIn("audit: ok", out.getvalue())


if __name__ == "__main__":
    unittest.main()
