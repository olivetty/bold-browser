"""Ads and trackers are blocked, with the real lists. Needs the network: python3 tests/shields.py"""
from lector import Agent, Checks, home, site, until

check = Checks()
folder, env = home()
# A name of its own for this computer: EasyList hides nothing on 127.0.0.1 and localhost.
base = site().replace("127.0.0.1", "7f000001.nip.io")
for shields in ["off", "on"]:
    env["LECTOR_SHIELDS"] = shields
    a = Agent(env, "--allow-private")
    if shields == "on":
        check("the lists come", until(lambda: (folder / "lists.dat").exists(), 40))
    a.call("read", url=base + "/ads", live=True)
    said = until(lambda: "waiting" not in (s := a.call("read")) and s) or a.call("read")
    check(f"{shields}: an ad", ("ad blocked" if shields == "on" else "ad came") in said, said)
    check(f"{shields}: the rest", "own came" in said, said)
    check(f"{shields}: the ad's place", ("TRAP" in said) == (shields == "off"), said)
    a.end()
    until(lambda: not (folder / "lector.sock").exists())
check.done()
