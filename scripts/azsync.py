"""Local sandbox CLI. Run with a new test vault and disposable data only."""
import argparse
import getpass
import json
import os
from pathlib import Path
import subprocess
import sys
import warnings

ROOT = Path(__file__).resolve().parents[1]
EXE = ROOT / "target" / "debug" / ("azsync-engine.exe" if os.name=="nt" else "azsync-engine")


def build(webdav=False):
    subprocess.run(["cargo","build","--offline","--locked","-p","azsync-engine"] + (["--features","webdav"] if webdav else []),cwd=ROOT,check=True)


def invoke(**args):
    result = subprocess.run([EXE],input=json.dumps(args,default=str).encode(),
                            capture_output=True, cwd=ROOT)
    if result.returncode:
        raise RuntimeError(result.stderr.decode().strip())
    return json.loads(result.stdout)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("op",choices=["init","sync","status","put","delete","restore","retry"])
    parser.add_argument("--vault",type=Path,required=True)
    parser.add_argument("--local",type=Path,required=True)
    parser.add_argument("--recovery",type=Path,help="new key file for init, existing key for recovery")
    parser.add_argument("--webdav", choices=["us","eu"],
                        help="sync encrypted records in pre-created AZSync-Encrypted-v1 only")
    parser.add_argument("--record")
    parser.add_argument("--version")
    parser.add_argument("--expected",action="append",help="repeat for every current branch")
    args=parser.parse_args()
    if not sys.stdin.isatty():
        parser.error("interactive terminal required")
    warnings.simplefilter("error",getpass.GetPassWarning)
    for name in ("vault","local","recovery"):
        path=getattr(args,name)
        if path is not None:
            setattr(args,name,path.resolve())
    if args.op=="init" and args.recovery is None:
        parser.error("specify a new recovery file outside the vault")
    if args.recovery and (args.vault in args.recovery.parents or args.local in args.recovery.parents):
        parser.error("use a separate recovery location")
    if args.webdav and args.op!="sync":
        parser.error("--webdav requires sync")
    build(bool(args.webdav))
    request=vars(args).copy()
    request.pop("webdav")
    if args.webdav:
        user=input("pCloud test account email: ").strip()
        remote_secret=getpass.getpass("pCloud password: ")
        request["webdav"]=[args.webdav,user,remote_secret]
    if args.op=="init" or not args.recovery:
        password=getpass.getpass("Test vault password: ")
        if args.op=="init" and (not password or password!=getpass.getpass("Confirm: ")):
            parser.error("password empty or different")
        request["password"]=password
    if args.op=="put":
        request["value"]=input("Test record value: ")
    try:
        print(json.dumps(invoke(**request),ensure_ascii=False,indent=2))
    except RuntimeError as exc:
        sys.exit(str(exc))


if __name__=="__main__":
    main()
