"""Which month a customer's next statement covers."""
import datetime

from statements.months import add_months


def next_period(customer):
    """The month after the customer's last statement, stepping by their billing interval."""
    last = datetime.date.fromisoformat(customer["last_statement"])
    return add_months(last.year, last.month, customer["interval_months"])
