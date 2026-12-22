"""Independent pCloud control. No redirects, no persisted credentials, no deletion."""
import argparse
import base64
import getpass
import hashlib
import http.client
from urllib.parse import urlsplit
import secrets
import errno
import socket
import ssl
import sys
import time
import warnings
import xml.etree.ElementTree as ET
from urllib import request, error

FOLDER = "/AZSync-PoC/"
HOSTS = {"us": "https://webdav.pcloud.com", "eu": "https://ewebdav.pcloud.com"}
PROP = (b'<D:propfind xmlns:D="DAV:"><D:prop><D:resourcetype/>'
        b'<D:current-user-privilege-set/></D:prop></D:propfind>')
DAV = "{DAV:}"


def safe_error(exc):
    """Show only the failure category and numeric/symbolic codes, never the URL."""
    reason = exc.reason if isinstance(exc, error.URLError) else exc
    if isinstance(reason, socket.gaierror):
        return f"DNS lookup failed ({reason.errno})"
    if isinstance(reason, ssl.SSLCertVerificationError):
        return f"TLS certificate verification failed ({getattr(reason, 'verify_code', None)})"
    if isinstance(reason, ssl.SSLError):
        return f"TLS handshake/stream error ({reason.errno})"
    if isinstance(reason, (TimeoutError, socket.timeout)):
        return "network timeout"
    if isinstance(reason, OSError):
        return "network error " + errno.errorcode.get(reason.errno, type(reason).__name__)
    return type(exc).__name__ + " (" + type(reason).__name__ + ")"


class NoRedirect(request.HTTPRedirectHandler):
    def redirect_request(self, *args):
        return None


def transport(origin, login, password, no_cache=False):
    auth = "Basic " + base64.b64encode((login + ":" + password).encode()).decode()
    opener = request.build_opener(NoRedirect())

    def send(method, path, body=None):
        headers = {"Authorization": auth, "User-Agent": "AZSync-Control/1"}
        if no_cache:
            headers["Cache-Control"] = "no-cache"
        if method == "PROPFIND":
            headers.update({"Depth": "1", "Content-Type": "application/xml"})
        if method == "PUT":
            headers["Content-Type"] = "application/octet-stream"
        req = request.Request(origin + path, data=body, headers=headers, method=method)
        start = time.monotonic()
        print("-->", method, "collection" if path == FOLDER else "child", flush=True)
        try:
            res = opener.open(req, timeout=20)
        except error.HTTPError as exc:
            res = exc
        with res:
            print("<--", method, res.code, round(time.monotonic()-start, 2), "s", flush=True)
            if (method, res.code) in {("PROPFIND", 207), ("GET", 200)}:
                data = res.read(1024*1024 + 1)
                if len(data) > 1024*1024:
                    raise ValueError("response too large")
                return res.code, data
            return res.code, b""
    return send


def check(origin, send, write, compare=False):
    try:
        status, data = send("PROPFIND", FOLDER, PROP)
    except OSError as exc:
        return "STOP: collection PROPFIND failed, no PUT: " + safe_error(exc)
    if status != 207:
        return "STOP: cannot verify collection"
    return checked_folder(origin, send, write, compare, data)


def checked_folder(origin, send, write, compare, data, second_payload=None):
    root = ET.fromstring(data)
    entries = root.findall(DAV+"response")
    if root.tag != DAV+"multistatus" or len(entries) != 1:
        return "STOP: not an empty verified test folder"
    entry = entries[0]
    if entry.findtext(DAV+"href", "").rstrip("/") not in (FOLDER[:-1], origin+FOLDER[:-1]):
        return "STOP: wrong collection"
    collection = False
    privileges = None
    for stat in entry.findall(DAV+"propstat"):
        if stat.findtext(DAV+"status", "").split()[1:2] != ["200"]:
            continue
        prop = stat.find(DAV+"prop")
        if prop is None:
            continue
        collection |= prop.find(DAV+"resourcetype/"+DAV+"collection") is not None
        granted = prop.find(DAV+"current-user-privilege-set")
        if granted is not None:
            privileges = {p.tag for p in granted.findall(DAV+"privilege/*")}
    if not collection:
        return "STOP: collection not confirmed"
    bind = None if privileges is None else bool(privileges & {DAV+p for p in ("bind","write","all")})
    print("Collection bind/write/all advertised:", bind if bind is not None else "unknown")
    if bind is False:
        return "STOP: no write privilege advertised, no PUT"
    if not write:
        return "READ ONLY: no upload attempted"
    if second_payload is not None:
        second = FOLDER + secrets.token_hex(12) + ".md"
        if send("GET", second)[0] != 404:
            return "STOP: second name unconfirmed"
        return transfer(send, second, second_payload)
    payload = secrets.token_bytes(128)
    path = FOLDER + hashlib.sha256(payload).hexdigest()
    if compare:
        print("A: no-cache, original 64-character object name")
    try:
        preflight, _ = send("GET", path)
    except OSError as exc:
        return "STOP: preflight GET failed, no PUT: " + safe_error(exc)
    if preflight != 404:
        return "STOP: cannot confirm unused name"
    result = transfer(send, path, payload)
    if not compare or result != "UNCONFIRMED: verification GET 404":
        return result
    # Only compare a second path after another complete, empty listing.
    print("B: no-cache, short .md name; checking collection again")
    try:
        status, again = send("PROPFIND", FOLDER, PROP)
        if status != 207:
            return "STOP: second folder check failed"
        return checked_folder(origin, send, write, False, again, payload)
    except OSError as exc:
        return "STOP: second preflight failed: " + safe_error(exc)


def transfer(send, path, payload):
    try:
        code, _ = send("PUT", path, payload)
        if code not in (200, 201, 204):
            return "STOP: PUT refused"
    except OSError as exc:
        print("PUT unconfirmed:", safe_error(exc))
    try:
        status, received = send("GET", path)
    except OSError as exc:
        return "UNCONFIRMED: verification GET failed after PUT: " + safe_error(exc)
    if status == 200 and received == payload:
        return "VERIFIED: 128 bytes read back; fixture retained"
    if status == 404:
        return "UNCONFIRMED: verification GET 404"
    return "UNCONFIRMED: GET did not verify fixture"


def compare_reads(origin, baseline, uncached, write):
    results = []
    for label, send in (("default", baseline), ("no-cache", uncached)):
        print("Read control:", label, flush=True)
        try:
            status, data = send("PROPFIND", FOLDER, PROP)
        except OSError as exc:
            print(label, safe_error(exc))
            continue
        if status in (401, 403):
            return f"STOP: HTTP {status}, no PUT"
        if status != 207:
            print(label, "unexpected HTTP", status)
            continue
        outcome = checked_folder(origin, send, False, False, data)
        if not outcome.startswith("READ ONLY"):
            return outcome
        results.append(data)
    if len(results) != 2:
        return "STOP: incomplete read controls, no PUT"
    if not write:
        return "READ ONLY: both collection checks passed"
    return checked_folder(origin, uncached, True, True, results[-1])


def trace_read(origin, user, secret):
    """One authenticated, read-only request. No redirects or automatic retries."""
    if origin not in HOSTS.values():
        raise ValueError("unexpected origin")
    proxies = request.getproxies()
    if proxies.get("https") or proxies.get("all"):
        return "STOP: direct trace unavailable with configured proxy"
    host = urlsplit(origin).hostname
    stage = "DNS"
    start = time.monotonic()

    def mark(label):
        nonlocal stage, start
        now = time.monotonic()
        print(stage, "OK", round(now-start, 3), "s", flush=True)
        stage, start = label, now

    try:
        addresses = socket.getaddrinfo(host, 443, type=socket.SOCK_STREAM)
        mark("TCP")
        if not addresses:
            return "STOP: no address"
        family, kind, proto, _, addr = addresses[0]
        print("First address family:", "IPv6" if family == socket.AF_INET6 else "IPv4", flush=True)
        with socket.socket(family, kind, proto) as raw:
            raw.settimeout(12)
            raw.connect(addr)
            mark("TLS")
            context = ssl.create_default_context()
            context.set_alpn_protocols(["http/1.1"])
            with context.wrap_socket(raw, server_hostname=host) as tls:
                mark("send PROPFIND")
                connection = http.client.HTTPSConnection(host, timeout=12, context=context)
                connection.auto_open = False
                connection.sock = tls
                auth = base64.b64encode((user + ":" + secret).encode()).decode()
                try:
                    connection.request("PROPFIND", FOLDER, body=PROP, headers={
                        "Depth": "1", "Content-Type": "application/xml", "Connection": "close",
                        "User-Agent": "AZSync-Control/1", "Authorization": "Basic " + auth})
                    mark("receive HTTP headers")
                    with connection.getresponse() as response:
                        mark("receive response body")
                        print("HTTP", response.status, flush=True)
                        if response.status != 207:
                            return "STOP: unexpected HTTP status"
                        data = response.read(1024*1024+1)
                        mark("parse XML")
                        if len(data) > 1024*1024:
                            return "STOP: oversized listing"
                        if ET.fromstring(data).tag != DAV+"multistatus":
                            return "STOP: unexpected XML"
                        mark("done")
                        return "READ ONLY: collection returned DAV multistatus; no PUT"
                finally:
                    connection.close()
    except (OSError, http.client.HTTPException, ET.ParseError) as exc:
        return f"STOP: {stage} after {time.monotonic()-start:.2f}s: {safe_error(exc)}; no PUT"


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("region", choices=HOSTS)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--trace-read", action="store_true", help="time one read-only HTTPS request")
    mode.add_argument("--diagnose", action="store_true", help="compare both collection reads without writing")
    mode.add_argument("--compare", action="store_true",
                      help="up to two no-cache PUTs in empty test folder, second with .md suffix")
    mode.add_argument("--write", action="store_true", help="one random 128-byte upload if empty")
    args = parser.parse_args()
    if not sys.stdin.isatty():
        parser.error("interactive terminal required")
    warnings.simplefilter("error", getpass.GetPassWarning)
    user = input("pCloud email: ").strip()
    secret = getpass.getpass("pCloud password: ")
    if not user or not secret or ":" in user or any(c in user+secret for c in "\r\n"):
        parser.error("invalid input")
    host = HOSTS[args.region]
    try:
        proxies = request.getproxies()
        print("HTTPS proxy configured:", bool(proxies.get("https") or proxies.get("all")))
        baseline = transport(host, user, secret)
        if args.trace_read:
            result = trace_read(host, user, secret)
        elif args.diagnose or args.compare:
            result = compare_reads(host, baseline, transport(host, user, secret, True), args.compare)
        else:
            result = check(host, baseline, args.write)
        print(result)
        sys.exit(0 if result.startswith(("VERIFIED", "READ ONLY")) else 1)
    except Exception as exc:
        sys.exit("Control stopped: "+safe_error(exc))
