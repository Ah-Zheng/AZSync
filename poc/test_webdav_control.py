import unittest
from webdav_control import check, HOSTS, NoRedirect

class Control(unittest.TestCase):
    def run_case(self, write=True, extra="", priv="", timeout=False, fail_get=0):
        calls = []
        saved = {}
        def send(method, path, body=None):
            calls.append(method)
            self.assertNotEqual(method, "OPTIONS")
            if method == "PROPFIND":
                return 207, f'''<multistatus xmlns="DAV:"><response><href>/AZSync-PoC/</href>
                <propstat><prop><resourcetype><collection/></resourcetype>{priv}</prop>
                <status>HTTP/1.1 200 OK</status></propstat></response>{extra}</multistatus>'''.encode()
            if method == "GET":
                if calls.count("GET") == fail_get:
                    raise TimeoutError("private details")
                return saved.get(path,(404,b""))
            self.assertEqual(method,"PUT")
            self.assertEqual(len(body),128)
            saved[path] = 200,body
            if timeout:
                raise TimeoutError()
            return 201,b""
        return check(HOSTS["us"],send,write),calls

    def test_read_only_guards(self):
        for args in [dict(write=False),dict(extra="<response/>"),
                     dict(priv="<current-user-privilege-set><privilege><read/></privilege></current-user-privilege-set>")]:
            self.assertNotIn("PUT",self.run_case(**args)[1])
        self.assertIsNone(NoRedirect().redirect_request())

    def test_control(self):
        for timeout in (False, True):
            result,calls = self.run_case(timeout=timeout)
            self.assertTrue(result.startswith("VERIFIED"))
            self.assertEqual(calls, ["PROPFIND", "GET", "PUT", "GET"])

    def test_get_timeouts(self):
        for stage, label, puts in [(1, "preflight", 0), (2, "verification", 1)]:
            result, calls = self.run_case(fail_get=stage)
            self.assertIn(label,result)
            self.assertNotIn("private details",result)
            self.assertEqual(calls.count("PUT"),puts)

    def test_compare_paths(self):
        for scenario in ("first_ok", "second_ok", "late"):
            writes = []
            saved = {}
            def send(method, path, body=None):
                if method == "PROPFIND":
                    extra = "<response/>" if scenario=="late" and writes else ""
                    return 207, f'''<multistatus xmlns="DAV:"><response><href>/AZSync-PoC/</href>
                    <propstat><prop><resourcetype><collection/></resourcetype></prop>
                    <status>HTTP/1.1 200 OK</status></propstat></response>{extra}</multistatus>'''.encode()
                if method == "GET":
                    return saved.get(path,(404,b""))
                writes.append((path,body))
                if scenario != "first_ok" and len(writes)==1:
                    raise TimeoutError()
                saved[path] = (200,body)
                return 201,b""
            result=check(HOSTS["us"],send,True,compare=True)
            self.assertEqual(len(writes),2 if scenario=="second_ok" else 1)
            self.assertEqual(result.startswith("VERIFIED"),scenario!="late")
            if scenario=="second_ok":
                self.assertTrue(writes[1][0].endswith(".md"))
                self.assertEqual(writes[0][1],writes[1][1])

    def test_safe_url_errors(self):
        from webdav_control import safe_error, socket, ssl, error
        for reason, expected in [(socket.gaierror(-2,"private"),"DNS"),
                                 (TimeoutError("private"),"timeout"),
                                 (ssl.SSLCertVerificationError(1,"private"),"TLS certificate"),
                                 (ConnectionResetError(54,"private"),"network error"),
                                 ("private","URLError")]:
            message = safe_error(error.URLError(reason))
            self.assertIn(expected,message)
            self.assertNotIn("private",message)

    def test_read_comparison_never_writes_after_failure(self):
        from webdav_control import compare_reads, error
        calls = []
        def failed(method,path,body):
            calls.append(method)
            raise error.URLError(TimeoutError())
        def ok(method,path,body):
            calls.append(method)
            return 207, b'''<multistatus xmlns="DAV:"><response><href>/AZSync-PoC/</href>
            <propstat><prop><resourcetype><collection/></resourcetype></prop>
            <status>HTTP/1.1 200 OK</status></propstat></response></multistatus>'''
        for a,b in [(ok,failed),(failed,ok),(failed,failed)]:
            self.assertIn("no PUT",compare_reads(HOSTS["us"],a,b,True))
        self.assertIn("READ ONLY",compare_reads(HOSTS["us"],ok,ok,False))
        self.assertEqual(calls,["PROPFIND"]*8)

    def test_phase_trace(self):
        from unittest.mock import patch
        import socket
        from webdav_control import trace_read
        with patch("webdav_control.request.getproxies", return_value={}), \
             patch("webdav_control.socket.getaddrinfo") as lookup, \
             patch("webdav_control.socket.socket") as sock, \
             patch("webdav_control.ssl.create_default_context") as context, \
             patch("webdav_control.http.client.HTTPSConnection") as client:
            lookup.return_value=[(socket.AF_INET,socket.SOCK_STREAM,0,"",("127.0.0.1",443))]
            conn=client.return_value
            response=conn.getresponse.return_value.__enter__.return_value
            response.status=207
            response.read.return_value=b'<multistatus xmlns="DAV:"/>'
            def run():
                return trace_read(HOSTS["us"],"fixture","secret")
            self.assertIn("READ ONLY",run())
            self.assertEqual(conn.request.call_args.args[:2],("PROPFIND","/AZSync-PoC/"))
            self.assertEqual(conn.request.call_count,1)
            for fn, stage in [(response.read,"receive response body"),(conn.getresponse,"receive HTTP headers"),
                              (conn.request,"send PROPFIND"),(context.return_value.wrap_socket,"TLS"),
                              (sock.return_value.__enter__.return_value.connect,"TCP"),(lookup,"DNS")]:
                fn.side_effect=TimeoutError("secret")
                result=run()
                self.assertIn(stage,result)
                self.assertNotIn("secret",result)
