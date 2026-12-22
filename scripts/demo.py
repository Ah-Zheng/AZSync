"""End-to-end, separate-process test. Does not touch the user's vault."""
from pathlib import Path
from tempfile import TemporaryDirectory
import secrets
from azsync import build,invoke

def demo(root):
    cloud=root/"shared"
    recovery=root/"recovery"
    password=secrets.token_hex(24)
    def call(device,op,**args):
        auth={"password":password} if device=="A" else {"recovery":recovery}
        if op=="init":
            auth["recovery"]=recovery
        return invoke(local=root/device,vault=cloud,op=op,record="home",**auth,**args)

    call("A","init")
    first=call("A","put",value="old")["created"]
    call("A","sync")
    assert call("B","sync")["heads"]==[first]
    cloud.rename(root/"offline")
    a=call("A","put",value="Mac",expected=[first])["created"]
    b=call("B","put",value="Windows",expected=[first])["created"]
    (root/"offline").rename(cloud)
    print("Offline: two independent edits persisted with shared folder disconnected")
    call("A","sync")
    call("B","sync")
    c=call("C","sync")
    assert c["conflicts"]==1 and set(c["heads"])=={a,b}
    print("Recovery: blank device C authenticated both branches")
    try:
        call("C","put",value="bad",expected=[first])
    except RuntimeError as exc:
        assert "Stale" in str(exc)
    else:
        raise AssertionError("stale edit accepted")
    merged=call("C","put",value="chosen",expected=[a,b])["created"]
    call("C","sync")
    assert call("A","sync")["heads"]==[merged]
    deleted=call("A","delete",expected=[merged])["created"]
    call("A","sync")
    assert call("B","sync")["heads"]==[deleted]
    restored=call("B","restore",expected=[deleted],version=first)["created"]
    call("B","sync")
    for device in "ABC":
        state=call(device,"sync")
        assert state["heads"]==[restored] and state["verified"]==6
        assert not state["pending"] and not state["conflicts"] and not state["queued"]
        assert [v["value"] for v in state["history"] if v["head"]]==["old"]
    assert len(list((cloud/"objects").iterdir()))==6
    print("Converged: 3 replicas, 6 immutable versions, 0 conflicts, 0 pending")

if __name__=="__main__":
    if not __debug__:
        raise RuntimeError("demo requires Python assertions")
    build()
    with TemporaryDirectory(prefix="azsync-demo-") as temp:
        demo(Path(temp))
