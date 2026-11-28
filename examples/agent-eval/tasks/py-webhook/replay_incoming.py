"""What happened this morning: the provider delivered these events to the running webhook."""
import glob, json, os, shutil, tempfile
os.environ["ORDERS_FILE"] = tmp = os.path.join(tempfile.mkdtemp(), "orders.json")
shutil.copy("data/orders.json", tmp)
from app import handle_webhook
for f in sorted(glob.glob("incoming/*.json")):
    print(f, handle_webhook(open(f, "rb").read()))
