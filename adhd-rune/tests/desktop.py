"""Integration smoke test. Run after cargo build with a working desktop display."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time
import http.server
import threading

exe = Path(__file__).resolve().parents[1] / 'target/debug/adhd'

class Page(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.send_header("Content-Type", "text/html")
        self.end_headers()
        self.wfile.write(b'<title>Testbed</title><input id=field><button onclick="document.title=field.value">Apply</button>')

def check(env):
    def run(name, /, *, reject=False, **args):
        request = dict(id=1, method="tools/call", params=dict(name=name,arguments=args))
        raw = subprocess.check_output([exe, "--mcp"], input=json.dumps(request)+"\n", text=True, env=env, timeout=40)
        result = json.loads(raw)["result"]
        assert result["isError"] == reject, (name,result)
        print(name, result['content'][0]['text'][:90],flush=True)
        return result["content"][0]["text"]

    assert len(json.loads(run("list_tabs"))) == 1
    env["ADHD_TAB"]="1"
    run("close_tab",id=1,reject=True)
    run("notes_write",pad="../invalid",text="x",reject=True)
    new = int(run("new_tab", command="printf 'hello-%s\\n' desktop", cwd="/tmp",focus=False))
    time.sleep(1)
    for attempt in range(25):
        output = run("read_tab",id=new)
        if "hello-desktop" in output: break
        time.sleep(.2)
    assert "hello-desktop" in output, output
    run("select_tab",id=new)
    run("rename_tab",id=new,title="test")
    run("send_text",id=new,text="echo \"$ADHD_TAB\"",enter=True)
    assert json.loads(run("list_tabs"))[-1]["active"]
    run("close_tab",id=new)
    run("notes_pads",action="create",name="Test")
    run("notes_write",text="# Hello")
    run("notes_write",text=" 🌊",append=True)
    run("notes_show",mode="view")
    time.sleep(.15)
    assert run("notes_read")=="# Hello 🌊"
    run("notes_pads",action="rename",to="Renamed")
    run("notes_pads",action="delete")
    assert list(Path(env["ADHD_HOME"]).glob("notes/trash/*-Renamed.md"))
    run("notes_show",close=True,mode="edit")
    run("music",action="sync_off")
    run("notify",text="Smoke test",seconds=1)
    if os.getenv("ADHD_XTEST"):
        x = lambda *args:subprocess.run(["xdotool",*args],check=True)
        x("search","--name","ADHD","windowfocus")
        x("key","ctrl+shift+t")
        time.sleep(.5)
        assert len(json.loads(run("list_tabs"))) == 2
        x("key","ctrl+shift+w","ctrl+shift+n")
        time.sleep(.4)
        x("type","Testing notes")
        time.sleep(.4)
        assert "Testing notes" in run("notes_read")
        x("key","ctrl+b")
        time.sleep(.3)
        assert "****" in run("notes_read")
        x("key","ctrl+shift+n","F7","F8","F10","ctrl+comma")
        time.sleep(.5)
        subprocess.run(["import","-window","root","/tmp/adhd-x.png"])
        x("key","Escape")
        time.sleep(.3)
        prefs = json.loads(Path(env["ADHD_HOME"],"settings.json").read_text())
        assert prefs["scene"]==1 and not prefs["visual"] and not prefs["audio"], prefs
        x("key","ctrl+equal","ctrl+0")
        subprocess.run(["xclip","-selection","clipboard"],input=b"echo test-paste")
        x("key","ctrl+v")
        time.sleep(.5)
        assert "test-paste" in run("read_tab",id=1)
        x("key","ctrl+u")
        subprocess.run(["xclip","-selection","clipboard","-t","image/png"],input=Path("/tmp/adhd-x.png").read_bytes())
        x("key","ctrl+v")
        time.sleep(.7)
        assert list(Path(env["ADHD_HOME"]).glob("clipboard/*.png"))
        x("key","ctrl+u")
    with http.server.HTTPServer(("127.0.0.1",0),Page) as server:
        threading.Thread(target=server.serve_forever,daemon=True).start()
        run("browser_open",url=f"http://127.0.0.1:{server.server_port}/")
        assert "Apply" in run("browser_read")
        run("browser_type",selector="#field",text="Miami")
        run("browser_click",text="Apply")
        assert run("browser_eval",script="Promise.resolve(document.title)")=="Miami"
        run("browser_screenshot")
        if os.getenv("ADHD_XTEST"):
            time.sleep(.5)
            subprocess.run(["import","-window","root","/tmp/adhd-web.png"])
        run("browser_back")
        run("browser_navigate",url=f"http://127.0.0.1:{server.server_port}/")
        run("browser_press",key="Tab")
        run("browser_close")
        time.sleep(.8)
        run("youtube")
        run("youtube",size=44,corner="bottom-left")
        run("youtube",url="https://example.invalid/",reject=True)
        run("youtube",close=True)
        server.shutdown()
    run("close_tab",id=1,force=True)

with tempfile.TemporaryDirectory() as root:
    env = dict(os.environ, ADHD_HOME=root, XDG_DATA_HOME=root, SHELL=os.getenv("TEST_SHELL","/bin/bash"))
    Path(root,"settings.json").write_text('{"sync":false}')
    app = subprocess.Popen([exe],env=env)
    try:
        path=Path(env.get("XDG_RUNTIME_DIR",root),"adhd-control",f"{app.pid}.sock")
        env.update(ADHD_PIPE=str(path), ADHD_TAB="")
        for i in range(100):
            if path.exists() or app.poll() is not None: break
            time.sleep(.1)
        assert path.exists(),app.poll()
        time.sleep(.6)
        check(env)
        assert app.wait(timeout=5)==0
    finally:
        if app.poll() is None:
            app.terminate()
            app.wait()
            path.unlink(missing_ok=True)
