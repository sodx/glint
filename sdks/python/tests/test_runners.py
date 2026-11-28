"""Test runners report through the SDK without changing what the run does.

    python3 -s -m unittest discover sdks/python/tests
"""

from __future__ import annotations

import os
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))

from glint import _tests  # noqa: E402


class Sides(unittest.TestCase):
    def test_expected_and_actual_from_messages(self) -> None:
        self.assertEqual(_tests._sides("assert 40 == 42\n +  where 40 = total()"), ("42", "40"))
        self.assertEqual(_tests._sides("21 != 22"), ("22", "21"))
        self.assertEqual(_tests._sides("assert x in y"), (None, None))
        self.assertEqual(_tests._sides("KeyError: 'plum'"), (None, None))


class UnittestResults(unittest.TestCase):
    def test_a_patched_result_counts_as_before_and_sends(self) -> None:
        import unittest.result as result_mod

        sent = []
        failures, summaries = _tests.send_failure, _tests.send_summary
        _tests.send_failure = lambda *a, **k: sent.append(("fail", a[1]))  # type: ignore[assignment]
        _tests.send_summary = lambda runner, counts, s, site=None: sent.append(("sum", counts))  # type: ignore[assignment]
        saved = {k: getattr(result_mod.TestResult, k) for k in ("addFailure", "addError", "addSubTest", "startTestRun", "stopTestRun")}
        try:
            _tests._patch_unittest(result_mod)

            class Case(unittest.TestCase):
                def test_ok(self) -> None:
                    pass

                def test_bad(self) -> None:
                    self.assertEqual(1, 2)

                def test_boom(self) -> None:
                    raise KeyError("x")

            suite = unittest.defaultTestLoader.loadTestsFromTestCase(Case)
            r = unittest.TestResult()
            r.startTestRun()
            suite.run(r)
            r.stopTestRun()
            self.assertEqual((r.testsRun, len(r.failures), len(r.errors)), (3, 1, 1))
            self.assertEqual(sorted(n for k, n in sent if k == "fail"), [f"{__name__}.UnittestResults.test_a_patched_result_counts_as_before_and_sends.<locals>.Case.test_bad", f"{__name__}.UnittestResults.test_a_patched_result_counts_as_before_and_sends.<locals>.Case.test_boom"])
            self.assertEqual([c for k, c in sent if k == "sum"], [{"failed": 1, "errors": 1, "passed": 1, "skipped": 0}])
        finally:
            _tests.send_failure, _tests.send_summary = failures, summaries
            for k, v in saved.items():
                setattr(result_mod.TestResult, k, v)
            result_mod.TestResult._glint = False


if __name__ == "__main__":
    unittest.main()
