import http.server,socketserver
P=b'''<!doctype html><title>t</title><iframe srcdoc="<script>new Image().src='http://127.0.0.1:8123/HIT-srcdoc'</script>"></iframe><iframe id=b></iframe><iframe src="http://127.0.0.1:8123/HIT-http"></iframe>
<iframe src="about:blank" onload="new Image().src='/HIT-blankload'"></iframe>
<script>new Image().src='/HIT-page';b.src=URL.createObjectURL(new Blob(["<script>new Image().src='http://127.0.0.1:8123/HIT-blob'<\\/script>"],{type:'text/html'}))</script>'''
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(s):
        print('REQ',s.path,flush=True); s.send_response(200); s.send_header('content-type','text/html'); s.end_headers(); s.wfile.write(P if s.path=='/' else b'x')
    def log_message(*a): pass
type('S',(socketserver.ThreadingTCPServer,),{'allow_reuse_address':True,'daemon_threads':True})(('127.0.0.1',8123),H).serve_forever()
