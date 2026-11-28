import logging
import os

LOG = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "logs", "app.log")


class OneLine(logging.Formatter):
    """One line per record: tracebacks go to the error tracker, not the log file."""

    def formatException(self, ei):
        return ""

    def format(self, record):
        record.exc_text = ""
        return super().format(record).rstrip()


def get_logger(name):
    log = logging.getLogger(name)
    if not log.handlers:
        os.makedirs(os.path.dirname(LOG), exist_ok=True)
        h = logging.FileHandler(LOG)
        h.setFormatter(OneLine("%(asctime)s %(levelname)s %(name)s %(message)s"))
        log.addHandler(h)
        log.setLevel(logging.INFO)
        log.propagate = False
    return log
