import unittest

import pytest

from cart import nightly_job, price, total


def test_total():
    assert total(["apple", "pear"]) == 41 + 1


def test_unknown_item():
    assert price("plum") == 0


def test_known_item():
    assert price("apple") == 20


@pytest.mark.skip(reason="later")
def test_later():
    pass


def test_job_logs_and_goes_on():
    assert nightly_job() == "done"


class CartCase(unittest.TestCase):
    def test_pear(self):
        self.assertEqual(price("pear"), 22)
