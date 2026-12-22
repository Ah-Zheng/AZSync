"""Interactive, no credential storage. Only the explicit flag enables a write."""
import argparse
import getpass
import pathlib
import subprocess
import sys
import warnings

parser = argparse.ArgumentParser()
parser.add_argument("region", choices=["us", "eu"])
mode = parser.add_mutually_exclusive_group()
mode.add_argument("--verify-pending", action="store_true", help="only GET locally recorded pending objects")
mode.add_argument("--audit", action="store_true",
                  help="read-only digest and size checks of up to 32 test objects")
mode.add_argument("--existing-only", action="store_true",
                  help="write a 128-byte fixture only in the existing AZSync-PoC folder, never create it")
mode.add_argument("--write-fixture", action="store_true",
                    help="create AZSync-PoC if missing and retain one 128-byte random file")
mode.add_argument("--diagnose", action="store_true",
                  help="read root metadata, show counts and fixed folder checks only, no writes")
mode.add_argument("--check-upload", action="store_true",
                  help="verify existing data or conditionally send one stable fixture in an empty test directory")
mode.add_argument("--plain-fixture", action="store_true",
                  help="one plain PUT to a fresh random name in empty AZSync-PoC, retain 128 bytes")
args = parser.parse_args()
if not sys.stdin.isatty():
    parser.error("use a private interactive terminal")
root = pathlib.Path(__file__).resolve().parents[1]
subprocess.run(["cargo", "build", "--locked", "-p", "azsync-webdav"], cwd=root, check=True)
command = [root / "target/debug/azsync-webdav", args.region]
if args.verify_pending:
    command.append("--verify-pending")
if args.audit:
    command.append("--audit")
if args.plain_fixture:
    command.append("--plain-fixture")
if args.check_upload:
    command.append("--check-upload")
if args.diagnose:
    command.append("--diagnose")
if args.write_fixture:
    command.append("--write-fixture")
if args.existing_only:
    command.append("--existing-only")
warnings.simplefilter("error", getpass.GetPassWarning)
user = input("pCloud email: ").strip()
secret = getpass.getpass("pCloud password: ")
if any(c in user + secret for c in "\r\n"):
    parser.error("invalid input")
sys.exit(subprocess.run(command, input=(user+"\n"+secret+"\n").encode()).returncode)
