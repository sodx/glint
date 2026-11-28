def summary(done, problems):
    audit = "ok" if not problems else f"{problems} problem" + ("s" if problems > 1 else "")
    return f"allocated {len(done)} orders, audit: {audit}"
