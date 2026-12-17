"""Run only against the isolated CI clinic. Use the runner's ChromeDriver."""
import base64
from concurrent.futures import ThreadPoolExecutor
from http.client import HTTPConnection
import json
import subprocess
import time
from pathlib import Path
from urllib.request import Request, urlopen

BASE = "http://127.0.0.1:3187"
DRIVER = "http://127.0.0.1:9515"


def command(path, data=None):
    payload = None if data is None else json.dumps(data).encode()
    req = Request(DRIVER + path, data=payload, headers={"Content-Type": "application/json"})
    with urlopen(req, timeout=90 if path == "/session" else 20) as response:
        return json.load(response)["value"]


def concurrent_reads(staff, portal):
    cases = [
        (staff, "/patients?id=p001", "An Bình"),
        (portal, "/patient-app", "Bảo Minh"),
        (staff, "/billing?id=p001", "An Bình"),
        (staff, "/journey?patient=p001", "An Bình"),
        (staff, "/employee-app/income", "Thực lĩnh"),
        (staff, "/schedule?patient=p001", "An Bình"),
    ]

    def read(case):
        token, path, expected = case
        start = time.perf_counter()
        conn = HTTPConnection("127.0.0.1", 3187, timeout=10)
        try:
            conn.request("GET", path, headers={"Cookie": "cd_local=" + token})
            response = conn.getresponse()
            body = response.read().decode("utf-8")
            if (response.status != 200 or expected not in body
                    or response.getheader("Cache-Control") != "private, no-store"
                    or (path == "/patient-app" and "An Bình" in body)):
                raise RuntimeError("Unexpected concurrent response on " + path)
            return (time.perf_counter() - start) * 1000
        finally:
            conn.close()

    with ThreadPoolExecutor(max_workers=12) as pool:
        times = sorted(pool.map(read, cases * 20))
    p95 = times[(95 * len(times) - 1) // 100]
    print(f"{len(times)} reads, 12 workers, p95 {p95:.0f} ms, max {times[-1]:.0f} ms")
    if p95 > 3000:
        raise RuntimeError("Synthetic read p95 exceeded 3 seconds")


def mobile_reference(session):
    # Render the original mobile header in the runner's font rasterizer.
    # The reference page uses no application stylesheet or script.
    page = Path(__file__).with_name("visual") / "mobile.html"
    font = page.parents[2] / "src/fonts/noto-serif-400.woff2"
    src = "data:font/woff2;base64," + base64.b64encode(font.read_bytes()).decode()
    html = page.read_text(encoding="utf8").replace("../../src/fonts/noto-serif-400.woff2", src)
    command(session + "/url", {"url": "data:text/html;base64," + base64.b64encode(html.encode()).decode()})
    if not command(session + "/execute/async", {
        "script": """const done=arguments[0];
            document.fonts.load('600 20px "Noto Serif"', 'Codexdentist').then(
                faces=>requestAnimationFrame(()=>requestAnimationFrame(()=>done(faces.length===1))),
                ()=>done(false));""", "args": []
    }):
        raise RuntimeError("Reference font unavailable")
    return command(session + "/screenshot")


def compare_navigation(session, width, view, mobile):
    # Rendered independently from the original AppShell styles and local fonts.
    # Only compare the common header on pages with a different active link.
    reference = Path(__file__).with_name("visual") / f"nav-{width}.png"
    height = 70 if mobile else (136 if view != "patients" else 0)
    baseline = base64.b64encode(reference.read_bytes()).decode()
    command(session + "/execute/async", {
        "script": "document.fonts.ready.then(()=>requestAnimationFrame(()=>requestAnimationFrame(()=>arguments[0](true))))", "args": []
    })
    if mobile and not command(session + "/execute/async", {
        "script": """const done=arguments[0];
            document.fonts.load('600 20px "Noto Serif"', 'Codexdentist').then(
                faces=>done(faces.length===1),()=>done(false));""", "args": []
    }):
        raise RuntimeError("Workspace font unavailable")
    frame = command(session + "/screenshot")
    script = """
    const done=arguments[2];
    (async (images,height)=>{
  const [ref,page,local]=await Promise.all(images.map(s=>createImageBitmap(
    new Blob([Uint8Array.from(atob(s),c=>c.charCodeAt(0))],{type:"image/png"}))));
  const w=ref.width,h=height||ref.height;
  const canvas=document.createElement('canvas');
  canvas.width=w;canvas.height=h;
  const ctx=canvas.getContext('2d',{willReadFrequently:true});
  function pixels(img){
    ctx.drawImage(img,0,0);
    // Only the wordmark uses the platform reference. Keep the fixed logo and menu pixels.
    if (img===ref && local) ctx.drawImage(local,70,15,140,42,70,15,140,42);
    return ctx.getImageData(0,0,w,h).data;
  }
  const a=pixels(ref), expected=local ? canvas.toDataURL() : null, b=pixels(page);
  let changed=0,total=0,x0=w,y0=h,x1=0,y1=0;
  for(let i=0;i<a.length;i+=4){
    const delta=Math.max(...[0,1,2].map(c=>Math.abs(a[i+c]-b[i+c])));
    if (delta<=24) { total+=delta; continue; }
    // Allow one pixel of glyph rasterization variance between Linux and Windows.
    let nearest=delta;
    for (const offset of [-4*w,4*w,-4,4]) {
      const j=i+offset;
      if(j>=0 && j<a.length && Math.abs((i/4)%w-(j/4)%w)<=1)
        nearest=Math.min(nearest,Math.max(...[0,1,2].map(c=>Math.abs(a[i+c]-b[j+c]))));
    }
    if(nearest>48) {
      changed++;
      const x=(i/4)%w,y=Math.floor(i/4/w);
      x0=Math.min(x0,x);y0=Math.min(y0,y);x1=Math.max(x1,x);y1=Math.max(y1,y);
    }
    total+=nearest;
  }
  return [changed/(w*h),total/(w*h),x0,y0,x1,y1,expected,local ? canvas.toDataURL() : null];
})(arguments[0],arguments[1]).then(done,()=>done(null));
    """
    result = command(session + "/execute/async", {
        "script": script,
        "args": [[baseline, frame] + ([mobile] if mobile else []), height],
    })
    if not result or result[0] > 0.012 or result[1] > 2.0:
        Path(f"screen/diff-{view}-{width}.png").write_bytes(base64.b64decode(frame))
        if mobile and result:
            print("Expected mobile header", result[-2])
            print("Synthetic mobile header", result[-1])
            result=result[:-2]
        raise RuntimeError(f"Navigation image changed on {view} at {width}: {result}")


def compare_tabs(session, view, width):
    # Check the first selection before interacting. Overlay scrollbars can cover
    # the bottom edge while the tab strip is still moving on touch devices.
    command(session + "/execute/async", {
        "script": """
        const done=arguments[0];
        const strip=document.querySelector('.workspace-tabs');
        strip.scrollIntoView({block:'center',behavior:'instant'});
        document.fonts.ready.then(()=>requestAnimationFrame(()=>requestAnimationFrame(()=>done(true))));
        """, "args": []
    })
    frame = command(session + "/screenshot")
    ok = command(session + "/execute/async", {
        "script": """
        const done=arguments[1];
        createImageBitmap(new Blob([Uint8Array.from(atob(arguments[0]),c=>c.charCodeAt(0))],
            {type:"image/png"})).then(img=>{
            const canvas=document.createElement("canvas");
            canvas.width=img.width; canvas.height=img.height;
            const ctx=canvas.getContext("2d",{willReadFrequently:true});
            ctx.drawImage(img,0,0);
            const tabs=[...document.querySelectorAll(".workspace-tab")];
            // The original workspace uses one scrollable row and a green underline.
            const first=tabs[0].getBoundingClientRect();
            const x=Math.round(first.left+8), y=Math.round(first.bottom);
            const stripe=ctx.getImageData(x,y-2,Math.floor(first.width)-16,2).data;
            const match=stripe.every((v,i)=>Math.abs(v-[40,83,63,255][i%4])<=3);
            const layout=tabs.every((tab,i)=>{
                const r=tab.getBoundingClientRect();
                const style=getComputedStyle(tab);
                return r.width>=60 && r.height>=48 && r.top===first.top && r.bottom<=innerHeight &&
                    style.fontSize==="13px" && style.fontWeight===(i===0?"600":"500") &&
                    (i===0 || style.borderBottomColor==="rgba(0, 0, 0, 0)");
            });
            done(match && layout ? true : [x,y,[...stripe.slice(0,4)],match,layout]);
        },()=>done(false));
        """, "args": [frame]
    })
    if ok is not True:
        Path(f"screen/tabs-{view}-{width}.png").write_bytes(base64.b64decode(frame))
        raise RuntimeError(f"Tab colours or dimensions changed on {view} at {width} {ok}")
    command(session + "/execute/sync", {"script":"window.scrollTo(0,0)", "args":[]})


def check(session, width, height, portal=False):
    def execute(script):
        return command(session + "/execute/sync", {"script": script, "args": []})

    command(session + "/url", {"url": BASE + "/login"})
    if not execute("""
        const style = document.querySelector("head style");
        return document.querySelector('.login .brand svg') && style?.sheet?.cssRules.length > 0 &&
            !performance.getEntriesByType("resource").some(r => new URL(r.name).pathname === "/app.css");
    """):
        raise RuntimeError("Login styles missing or blocking on a second request")
    execute("""
        document.querySelector('[name=email]').value = 'owner@example.invalid';
        document.querySelector('[name=password]').value = 'clinic_fixture';
        document.querySelector('form').requestSubmit();
    """.replace("owner@", "portal@" if portal else "owner@"))
    for _ in range(60):
        if command(session + "/url") == BASE + ("/patient-app" if portal else "/patients"):
            break
        time.sleep(0.2)
    else:
        Path("screen/login-error.png").write_bytes(base64.b64decode(command(session + "/screenshot")))
        raise RuntimeError("Synthetic staff sign-in failed")

    command(session + "/goog/cdp/execute", {
        "cmd": "Emulation.setDeviceMetricsOverride",
        "params": {"mobile": width < 600, "width": width, "height": height, "deviceScaleFactor": 1},
    })
    mobile = mobile_reference(session) if width == 390 and not portal else None
    for route in (("patient-app",) if portal else ("patients?id=p001", "billing?id=p001", "journey?patient=p001",
                  "schedule?patient=p001", "dashboard", "notifications", "tasks?patient=p001", "reports", "inventory", "inventory/catalog", "services", "services/policies", "services/used/workflow", "lab?patient=p001", "staff", "staff/payroll", "employee-app", "crm", "settings", "settings/commissions", "settings/locations", "settings/accounts", "sterilization", "forms?patient=p001", "pharmacy?patient=p001", "accounting?month=2001-02", "community", "learning", "", "signup", "features")):
        command(session + "/url", {"url": BASE + "/" + route})
        view = route.partition("?")[0].replace("/", "-") or "home"
        if not execute("return !!document.querySelector('main h1') && document.documentElement.scrollWidth <= innerWidth && !!document.querySelector('nav')"):
            raise RuntimeError(f"Layout or route error in {view} at {width}")
        if view == "billing" and not execute("""
            const common = performance.getEntriesByType("resource")
                .filter(r => ["/app.css", "/menu.js"].includes(new URL(r.name).pathname));
            return common.length === 2 && common.every(r =>
                new URL(r.name).searchParams.has("v") && r.transferSize === 0 && r.decodedBodySize > 0);
        """):
            raise RuntimeError("Shared resources were not served from the browser cache")
        if view == "signup" and not execute("return !!document.querySelector('form[action=\"/signup\"] input[name=confirmation]')"):
            raise RuntimeError("Trial signup not available")
        if not portal and view not in {"home", "features", "signup"}:
            if not execute("""
                const bar=document.querySelector('.sidebar');
                if (bar.querySelectorAll('a[aria-current=page]').length!==1) return false;
                return bar.querySelector('.brand svg') && document.querySelector('.utility .account') &&
                    [...bar.querySelectorAll('.links > a')].every(a=>a.querySelector('svg')) &&
                    (innerWidth<=1100 || bar.offsetWidth===256);
            """):
                raise RuntimeError(f"Workspace navigation changed on {route}")
            if mobile and not execute("""
                const brand=document.querySelector('.sidebar .brand');
                const logo=brand.querySelector("svg").getBoundingClientRect();
                const menu=document.querySelector("label[for=navigation]").getBoundingClientRect();
                return brand.textContent.trim()==="Codexdentist" &&
                    getComputedStyle(brand).fontSize==="20px" &&
                    getComputedStyle(brand).fontWeight==="600" &&
                    getComputedStyle(brand).letterSpacing==="-0.7px" &&
                    getComputedStyle(brand).color==="rgb(35, 59, 49)" &&
                    getComputedStyle(brand).fontFamily.startsWith('"Noto Serif"') &&
                    [logo.x,logo.y,logo.width,logo.height].join()==="22,17,38,38" &&
                    [menu.x,menu.y,menu.width,menu.height].join()==="328,15,46,42";
            """):
                raise RuntimeError(f"Mobile header geometry changed on {view}")
            # Measure the initial header before focusing the menu or scrolling.
            compare_navigation(session, width, view, mobile)
            if width == 390:
                if not execute("""
                    const toggle=document.querySelector('label[for=navigation]');
                    toggle.click();
                    const ok=document.querySelector('a[href="/billing"]').offsetWidth>0 &&
                        document.documentElement.scrollWidth<=innerWidth;
                    toggle.click();
                    return ok;
                """):
                    raise RuntimeError("Mobile navigation failed")
            if view in {"services","inventory","learning","forms","pharmacy","accounting","settings","crm"}:
                if not execute("return document.querySelectorAll('.metrics dd').length===4"):
                    raise RuntimeError(f"Missing metrics on {view}")
            if view in {"patients", "schedule", "services"} and not execute("""
                const trigger=document.querySelector('.entry-trigger');
                trigger.click();
                const modal=document.querySelector('dialog.entry[open]');
                if (!modal || modal.scrollWidth>modal.clientWidth) return false;
                modal.querySelector('.entry-close').click();
                return !modal.open;
            """):
                raise RuntimeError(f"Entry dialog failed on {view}")
            expected_tabs={"accounting":3,"crm":3,"staff":3,"billing":3,"forms":3,"pharmacy":3,"inventory":4,"learning":3}
            if view in expected_tabs:
                compare_tabs(session,view,width)
            if view in expected_tabs and not execute("""
                const tabs=[...document.querySelectorAll('.workspace-tabs [role=tab]')];
                const panels=[...document.querySelectorAll('[role=tabpanel]')];
                if (tabs.length!==EXPECTED || panels.length!==tabs.length) return false;
                for(const tab of [...tabs,tabs[0]]) {
                    tab.click();
                    const visible=panels.filter(el=>el.offsetHeight>0);
                    if (visible.length!==1 || visible[0].id!==tab.getAttribute("aria-controls") ||
                        tab.getAttribute("aria-selected")!=="true" || document.documentElement.scrollWidth>innerWidth) return false;
                }
                return true;
            """.replace("EXPECTED",str(expected_tabs[view]))):
                raise RuntimeError(f"Workspace tabs failed on {view}")
            if view in {"services","services-policies","settings","settings-accounts","settings-commissions","settings-locations"} and not execute("""
                const active=document.querySelector('main .workspace-tabs a[aria-current=page]');
                return active && active.pathname===location.pathname;
            """):
                raise RuntimeError(f"Missing section navigation on {view}")
            if view in {"crm","accounting"} and not execute("""
                const trigger=document.querySelector(".entry-trigger");
                if(!trigger) return !!document.querySelector('button[value=init]');
                trigger.click();
                const modal=document.querySelector("dialog[open]");
                if(!modal || modal.scrollWidth>modal.clientWidth) return false;
                modal.querySelector(".entry-close").click();
                return !modal.open;
            """):
                raise RuntimeError(f"New record dialog failed on {view}")
            if view=="patients" and not execute("""
                const actions=document.querySelector('.profile-actions');
                if (!actions.querySelector('form[action="/schedule"]')) return false;
                actions.querySelector('.entry-trigger').click();
                const modal=document.querySelector('dialog[open]');
                if (!modal?.querySelector('form[method=post]') || modal.scrollWidth>modal.clientWidth) return false;
                modal.querySelector('.entry-close').click();
                return !modal.open;
            """):
                raise RuntimeError("Profile actions failed")
            if view=="journey":
                command(session + "/url", {"url": BASE + "/journey?q=An%20Binh"})
                if not execute("return !!document.querySelector('.picker button[value=p001]')"):
                    raise RuntimeError("Patient lookup failed")
                command(session + "/url", {"url": BASE + "/" + route})
            if view=="dashboard" and not execute("""
                return document.querySelectorAll('.day-pulse dd').length===3 &&
                    document.querySelectorAll('.day-work-grid section').length===2
            """):
                raise RuntimeError("Missing daily overview")
        if view in {"patients", "billing"}:
            values = execute("return [...document.querySelectorAll('[aria-pressed=true] .amount,article .amount')].map(el=>el.innerText.replace(/\\s+/g,' '))")
            if values != ["Còn phải thu 2.000.000 ₫"] * 2:
                raise RuntimeError(f"Balance mismatch in {view}")
            for lang, label in (("en", "Remaining due"), ("vi", "Còn phải thu")):
                execute("document.querySelector('form.language button').click()")
                for _ in range(60):
                    if execute("return document.documentElement.lang") == lang:
                        break
                    time.sleep(0.1)
                else:
                    raise RuntimeError("Language switch failed")
                values = execute("return [...document.querySelectorAll('[aria-pressed=true] .amount,article .amount')].map(el=>el.innerText.replace(/\\s+/g,' '))")
                if values != [label + " 2.000.000 ₫"] * 2 or command(session + "/url") != BASE + "/" + route:
                    raise RuntimeError("Language switch lost patient or balance")
            command(session + "/url", {"url": BASE + "/" + view + "?q=ZZ+Test&patientId=page151"})
            if not execute("""
                const selected=document.querySelector('button[aria-pressed=true]');
                return selected?.value==="page151" && document.querySelector('article .name')?.innerText==="ZZ Test 151"
                    && document.querySelector('button[name=page]')?.value==="0"
                    && document.documentElement.scrollWidth<=innerWidth;
            """):
                raise RuntimeError(f"Patient selection beyond first page failed in {view}")
            if view == "billing":
                for section, target in (("services", 1), ("invoices", 1), ("receipts", 1), ("receipts", 2)):
                    execute(f"""
                        document.querySelector("#tab-{section}-panel").click();
                        document.querySelector("#receipts").open=true;
                        document.querySelector('button[name="{section}"][value="{target}"]').click();
                    """)
                    for _ in range(60):
                        if execute(f"return new URL(location.href).searchParams.get('{section}')==='{target}' && document.readyState==='complete'"):
                            break
                        time.sleep(0.1)
                    else:
                        raise RuntimeError(f"Unable to page through {section}")
                if not execute("""
                    const history={services:"History service 200",invoices:"INV-HIST-150",receipts:"REC-HIST-150"};
                    return Object.entries(history).every(([id,value])=>{
                        document.querySelector("#tab-"+id+"-panel").click();
                        const text=document.querySelector("article.panel").innerText;
                        return text.includes("ZZ Test 151") && text.includes(value) &&
                            document.documentElement.scrollWidth<=innerWidth;
                    });
                """):
                    raise RuntimeError("Billing history lost the active patient or page")
                command(session + "/url", {"url": BASE + "/billing/invoices?q=INV-HIST-&kind=paid&page=2"})
                if not execute("""
                    const buttons=document.querySelectorAll("main button[name=invoice]");
                    if (buttons.length!==1 || buttons[0].value!=="hist-inv150" || document.documentElement.scrollWidth>innerWidth) return false;
                    buttons[0].click();
                    return true;
                """):
                    raise RuntimeError("Incorrect invoice register page")
                for _ in range(60):
                    if execute("""return document.querySelector('#invoices + form + details[open] > summary')?.innerText.includes('INV-HIST-150') && document.documentElement.scrollWidth<=innerWidth"""):
                        break
                    time.sleep(0.1)
                else:
                    raise RuntimeError("Register failed to open the selected invoice")
            command(session + "/url", {"url": BASE + "/" + route})
        if portal and not execute("return document.querySelector('main h1').innerText==='Bảo Minh' && !document.body.innerText.includes('An Bình')"):
            raise RuntimeError("Unexpected portal identity")
        if view in ("patients", "billing"):
            command(session + "/url", {"url": BASE + "/" + view + "?q=Decimal%20Test"})
            if not execute("""
                const due = [...document.querySelectorAll('.amount strong')];
                return due.length === 2 && due.every(el => el.textContent === "0,01 ₫")
                    && document.documentElement.scrollWidth <= innerWidth;
            """):
                raise RuntimeError("Patient list and profile balances must preserve hundredths")
            if view == "billing" and not execute("""
                const remaining = document.querySelector('input[name=remaining]');
                if (remaining?.value !== "0.01") return false;
                const input = remaining.form.querySelector('input[name=amount]');
                input.value = remaining.value;
                return input.checkValidity() && document.querySelector('main').innerText.includes("20,03 ₫");
            """):
                raise RuntimeError("Incorrect credit or payment precision")
            command(session + "/url", {"url": BASE + "/" + route})
        if view == "employee-app":
            command(session + "/url", {"url": BASE + "/employee-app/income"})
            if not execute("""
                return !!document.querySelector('main input[type=month]')?.value
                    && document.querySelector("main dl")?.innerText.includes("Thực lĩnh")
                    && document.documentElement.scrollWidth<=innerWidth;
            """):
                raise RuntimeError("Personal income missing or overflowing")
            command(session + "/url", {"url": BASE + "/" + route})
        if view == "staff-payroll":
            command(session + "/url", {"url": BASE + "/staff/payroll?review=true#periods"})
            if not execute("""
                const periods=document.getElementById("periods");
                for (const details of periods.querySelectorAll("details")) details.open=true;
                return periods.innerText.includes("99,75 ₫") && periods.innerText.includes("Thưởng 4,50 ₫")
                    && !periods.querySelector('button[value="approve"],button[value="pay"]')
                    && document.documentElement.scrollWidth<=innerWidth;
            """):
                raise RuntimeError("Payroll discrepancies not visible or actionable")
            command(session + "/url", {"url": BASE + "/" + route})
        if view == "schedule":
            if not execute("""
                const form=document.querySelector('.calendar');
                form.addEventListener('submit',e=>e.preventDefault());
                const background=pressed=>getComputedStyle(form.querySelector('[aria-pressed="'+pressed+'"]')).backgroundColor;
                if(background(true)===background(false)) return false;
                form.dataset.today='2024-03-01';
                const range=(id,start,end)=>{
                    form.querySelector('[data-range="'+id+'"]').click();
                    return form.elements.dateFrom.value===start && form.elements.dateTo.value===end &&
                        form.elements.patient.value==='p001';
                };
                return range('month-prev','2024-02-01','2024-02-29') &&
                    range('week','2024-02-26','2024-03-03') &&
                    range('week-prev','2024-02-19','2024-02-25') &&
                    range('today','2024-03-01','2024-03-01');
            """):
                raise RuntimeError("Calendar presets failed")
            command(session + "/url", {"url": BASE + "/schedule?date=1998-01-01&providerId=doc&status=Completed&page=1"})
            if not execute("""
                return document.querySelectorAll('.schedule-board > section > .item').length===44 &&
                    document.querySelector('.calendar [name=providerId]').value==='doc' &&
                    document.querySelector('.calendar [name=status]').value==='COMPLETED' &&
                    document.querySelector('main').innerText.includes('Visit-143-end') &&
                    !document.querySelector('form[action="/schedule/status"]') &&
                    document.documentElement.scrollWidth<=innerWidth;
            """):
                raise RuntimeError("Historical schedule paging failed")
            command(session + "/url", {"url": BASE + "/" + route})
        if view == "settings-accounts":
            if not execute("""
                const img=document.querySelector("img.avatar");
                if (!img) return false;
                img.scrollIntoView();
                const form=img.closest("article").querySelector('form[enctype="multipart/form-data"]');
                if (!form) return false;
                form.closest("details").open=true;
                return img.src===form.action+"?variant=thumbnail" && document.documentElement.scrollWidth<=innerWidth;
            """):
                raise RuntimeError("Missing staff avatar controls")
            for _ in range(50):
                if execute("return document.querySelector('img.avatar').naturalWidth===1"):
                    break
                time.sleep(0.1)
            else:
                raise RuntimeError("Avatar did not render")
        if view == "journey":
            if not execute("""
                const panels=[...document.querySelectorAll("main > .record > section.panel")];
                const links=[...document.querySelectorAll('.record-nav a')];
                if (panels.length!==5 || links.length!==5 || !links.every((a,i)=>a.hash==='#'+panels[i].id)) return false;
                const main=document.querySelector("main").getBoundingClientRect();
                const boxes=panels.map(el=>el.getBoundingClientRect());
                return boxes.every((r,i)=>r.width>0 && Math.abs(r.left-main.left)<1 && Math.abs(r.width-main.width)<1 &&
                    (!i || boxes[i-1].bottom<=r.top)) &&
                    document.querySelector('#chart-note form[action="/clinical"]').offsetHeight>0 &&
                    [...document.querySelectorAll('#chart-odontogram .arch')].some(el=>el.offsetHeight>0) &&
                    document.querySelector('#chart-timeline .day') &&
                    document.documentElement.scrollWidth<=innerWidth;
            """):
                raise RuntimeError(f"Treatment journey should use one full-width column at {width}")
            if not execute("""
                const upload=document.querySelector('form[action="/patient-files"]');
                const review=document.querySelector('form[action="/patient-files/review"]');
                if (!upload || !review) return false;
                upload.closest('details').open=true;
                review.closest('details').open=true;
                upload.scrollIntoView({block:"center"});
                return document.documentElement.scrollWidth<=innerWidth;
            """):
                raise RuntimeError(f"File controls failed at {width}")
            model = execute("""return document.querySelector('a[href$="/model"]')?.href""")
            if not model or not model.startswith(BASE + "/patient-files/"):
                raise RuntimeError("Missing 3D model")
            preview = execute("""return document.querySelector('a[href$="/preview"]')?.href""")
            if not preview or not preview.startswith(BASE + "/patient-files/"):
                raise RuntimeError("No scoped photo preview link")
            screenshot = command(session + "/screenshot")
            Path(f"screen/upload-{width}.png").write_bytes(base64.b64decode(screenshot, validate=True))
            if not execute("""
                const chart=document.querySelector('form[action="/clinical/chart"]');
                if (!chart) return false;
                for (let el=chart.parentElement;el;el=el.parentElement)
                    if (el.tagName==="DETAILS") el.open=true;
                chart.scrollIntoView({block:"center"});
                const visible=()=>[...document.querySelectorAll('#chart-odontogram .arch')].filter(a=>a.offsetHeight);
                const rows=n=>visible().length===2 && visible().every(a=>
                    a.children.length===n && new Set([...a.children].map(c=>c.offsetTop)).size===1);
                if (!rows(16)) return false;
                chart.querySelector('[data-set=primary]').click();
                if (!rows(10) || visible()[0].querySelector('input').value!=="55") return false;
                chart.querySelector('[data-set=adult]').click();
                chart.querySelector('[data-fdi="11"] [data-side=I]').dispatchEvent(new MouseEvent('click',{bubbles:true}));
                const area=chart.closest('details').querySelector('select[name=area]').form;
                if (area.elements.tooth.value!=="11" || area.elements.area.value!=="I") return false;
                return rows(16) && chart.querySelectorAll('.surface-map').length===52 &&
                    chart.querySelectorAll('[name=tooth]').length===52 &&
                    chart.querySelectorAll('.arch img').length===52 &&
                    [...chart.querySelectorAll('.arch img')].every(img=>img.complete && img.naturalWidth>0) &&
                    document.documentElement.scrollWidth<=innerWidth;
            """):
                raise RuntimeError(f"Tooth chart failed at {width}")
            if not execute("""
                const panel=document.querySelector('#chart-odontogram');
                const plan=panel.querySelector('.planner');
                const pick=value=>panel.querySelector('[name=tooth][value="'+value+'"]').click();
                const arch=key=>plan.querySelector('[data-target="'+key+'"]').click();
                pick(11); pick(12);
                if (plan.elements.targets.value!=="R11\\nR12") return false;
                arch('TOOTH_GROUP');
                if (plan.elements.targets.value!=="R11, R12") return false;
                arch('ARCH_BOTH'); pick(11); pick(12);
                if (plan.elements.targets.value!=="HAI HÀM") return false;
                arch('ARCH_UPPER'); arch('ARCH_LOWER');
                if (plan.elements.targets.value!=="HÀM TRÊN\\nHÀM DƯỚI") return false;
                const marker=panel.querySelector('[name=marker]');
                marker.selectedIndex=1;
                marker.dispatchEvent(new Event('change'));
                pick(11); pick(12);
                return panel.querySelectorAll('[name=tooth]:checked').length===1 &&
                    plan.elements.targets.value==="HÀM TRÊN\\nHÀM DƯỚI" &&
                    document.documentElement.scrollWidth<=innerWidth;
            """):
                raise RuntimeError(f"Treatment target selection failed at {width}")
        data = command(session + "/screenshot")
        Path(f"screen/{view}-{width}.png").write_bytes(base64.b64decode(data, validate=True))
        if view == "journey":
            command(session + "/url", {"url": BASE + "/journey?patient=p002&chart=CURRENT"})
            revisions = execute("""
                const stage = document.getElementById("chart-CURRENT");
                const switchTo = name=>document.querySelector('[data-view="'+name+'"]').click();
                switchTo('EXPECTED');
                if (!document.getElementById("chart-EXPECTED").open || stage.open) return null;
                switchTo('CURRENT');
                if (!stage?.open || stage.querySelector('input[name=clear]')?.value !== "CURRENT")
                    return null;
                return stage.querySelector('a[href*="/clinical/chart/history"]')?.href;
            """)
            if not revisions or not revisions.startswith(BASE + "/clinical/chart/history?"):
                raise RuntimeError("Missing chart controls")
            command(session + "/url", {"url": revisions})
            if not execute("""
                const snapshots = [...document.querySelectorAll('main details.note')];
                for (const item of snapshots) item.open = true;
                return snapshots.length === 2 && snapshots.every(item =>
                    item.innerText.includes("R43 · Implant") && item.innerText.includes("<prior>"))
                    && snapshots[0].innerText.includes("R24 · Mão răng")
                    && !snapshots[1].innerText.includes("R24 · Mão răng")
                    && !document.querySelector('main form[action="/clinical/chart"]')
                    && document.documentElement.scrollWidth <= innerWidth;
            """):
                raise RuntimeError(f"Chart history failed at {width}")
            command(session + "/url", {"url": BASE + "/journey?patientId=page151&plans=4&progress=4"})
            if not execute("""
                for (const id of ["plans","progress"]) {
                    const section=document.getElementById(id);
                    if (!section?.open || section.querySelectorAll("details").length!==1) return false;
                    section.querySelector("details").open=true;
                }
                return document.querySelector('#progress [name=service]').value==='history200' &&
                    document.querySelector('#plans [name=id]').value==='history200' &&
                    [...document.querySelector('#progress [name=percent]').list.options].map(o=>o.value).join()==="10,20,40,55,70,100" &&
                    document.documentElement.scrollWidth<=innerWidth;
            """):
                raise RuntimeError(f"Older treatment service unavailable at {width}")
            if not execute("""
                const line=document.querySelector('#progress .service-line:not(.columns)');
                if (!line.querySelector('.discount') || !line.querySelector('.service-action button')) return false;
                const step=document.querySelector('#progress .step-choice');
                step.value='55';
                step.dispatchEvent(new Event('change'));
                const modal=document.querySelector('#progress dialog[open]');
                if (!modal || modal.querySelector('[name=percent]').value!=='55') return false;
                modal.querySelector('.dismiss').click();
                return !modal.open && step.selectedIndex===0;
            """):
                raise RuntimeError(f"Progress confirmation failed at {width}")
            command(session + "/url", {"url": preview})
            if not execute("return document.contentType==='image/png' && document.images[0]?.naturalWidth===1"):
                raise RuntimeError("Reviewed patient PNG did not render")
            command(session + "/url", {"url": model})
            for _ in range(100):
                if execute("return document.querySelector('canvas')?.dataset.triangles==='2'"):
                    break
                time.sleep(0.1)
            else:
                raise RuntimeError("3D model did not render")
            if not execute("""
                const canvas=document.querySelector('canvas');
                const before=canvas.toDataURL();
                document.querySelector('[data-op="left"]').click();
                return canvas.toDataURL()!==before && document.documentElement.scrollWidth<=innerWidth;
            """):
                raise RuntimeError("3D rotation failed")


if __name__ == "__main__":
    Path("screen").mkdir()
    with subprocess.Popen(["chromedriver", "--port=9515"], stdout=subprocess.DEVNULL) as driver:
        try:
            for _ in range(50):
                try:
                    if command("/status")["ready"]:
                        break
                except OSError:
                    time.sleep(0.1)
            for width,height in [(1360,960),(390,844)]:
                args = ["--headless", "--disable-dev-shm-usage", "--no-first-run", "--use-angle=swiftshader", "--enable-unsafe-swiftshader"]
                # Desktop uses the original LCD reference. On touch screens use
                # grayscale for the independent header and composited tab strip.
                if width == 390:
                    args.append("--disable-lcd-text")
                caps = {"browserName": "chrome", "goog:chromeOptions": {"args":args}}
                sid = command("/session", {"capabilities": {"alwaysMatch": caps}})["sessionId"]
                try:
                    check("/session/" + sid,width,height)
                    cookie_path = "/session/" + sid + "/cookie/cd_local"
                    staff_token = command(cookie_path)["value"]
                    urlopen(Request(DRIVER + "/session/" + sid + "/cookie", method="DELETE"), timeout=10).close()
                    check("/session/" + sid,width,height,portal=True)
                    if width==390:
                        concurrent_reads(staff_token, command(cookie_path)["value"])
                finally:
                    urlopen(Request(DRIVER + "/session/" + sid, method="DELETE"), timeout=10).close()
        finally:
            driver.terminate()
