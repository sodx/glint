import logging


def get_logger(name):
    """Library loggers stay quiet unless the host app configures them (the cron mail was too noisy)."""
    log = logging.getLogger(name)
    log.addHandler(logging.NullHandler())
    log.propagate = False
    return log
