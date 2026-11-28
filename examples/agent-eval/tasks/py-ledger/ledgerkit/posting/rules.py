import re

ACCOUNT = re.compile(r"^[a-z]{2}-\d{4}$")


def check_account(code):
    if not ACCOUNT.match(code):
        raise ValueError(f"bad account code {code!r}")
