const search = document.querySelector("#menu-search");
const menu = search.closest(".links");
const links = [...menu.querySelectorAll(":scope > a")];
const fold = s => s.toLowerCase().normalize("NFD").replace(/\p{M}/gu, "").replaceAll("đ","d").trim();
function filterMenu() {
  const words = fold(search.value).split(/\s+/);
  for (const link of links) {
    const title = fold(link.textContent);
    link.hidden = !words.every(w => title.includes(w));
  }
  for (const heading of menu.querySelectorAll(":scope > small:not(#menu-empty)")) {
    let next = heading.nextElementSibling;
    while (next?.matches("a[hidden]")) next = next.nextElementSibling;
    heading.hidden = !next?.matches("a");
  }
  menu.querySelector("#menu-empty").hidden = links.some(link => !link.hidden);
}
search.addEventListener("input", filterMenu);
search.addEventListener("keydown", e => {
  if (e.key === "Escape") { search.value = ""; filterMenu(); }
  if (e.key === "Enter") links.find(link => !link.hidden)?.click();
});
filterMenu();

const sectionNav = document.querySelector(".record-nav");
if (sectionNav) {
  const tabs = [...sectionNav.querySelectorAll("a")];
  const sections = tabs.map(tab => document.getElementById(tab.hash.slice(1)));
  let active;
  function highlightSection() {
    const threshold = sectionNav.getBoundingClientRect().bottom + 36;
    const end = window.scrollY + window.innerHeight >= document.documentElement.scrollHeight - 2;
    const target = tabs.findIndex(tab => tab.hash === location.hash);
    const index = end ? (target >= 0 && sections[target].getBoundingClientRect().top >= threshold - 36 ? target : tabs.length - 1)
      : Math.max(0, sections.findLastIndex(panel => panel.getBoundingClientRect().top <= threshold));
    if (active === tabs[index]) return;
    active?.removeAttribute("aria-current");
    active = tabs[index];
    active.setAttribute("aria-current","location");
    const bounds = sectionNav.getBoundingClientRect(), rect = active.getBoundingClientRect();
    if (rect.left < bounds.left || rect.right > bounds.right)
      sectionNav.scrollLeft += rect.left - bounds.left - (bounds.width - rect.width)/2;
  }
  window.addEventListener("scroll",highlightSection,{passive:true});
  window.addEventListener("resize",highlightSection);
  window.addEventListener("hashchange",highlightSection);
  sectionNav.parentElement.addEventListener("toggle",highlightSection,true);
  highlightSection();
}

for (const bar of document.querySelectorAll(".chart-stages")) {
  bar.hidden = false;
  const buttons = bar.querySelectorAll("[data-view]");
  function show(stage) {
    for (const button of buttons) {
      const active = button.dataset.view===stage;
      button.setAttribute("aria-pressed",active);
      const panel = document.getElementById(button.getAttribute("aria-controls"));
      if (!panel) continue;
      panel.hidden = !active;
      panel.open = active;
    }
  }
  for (const button of buttons) button.onclick = () => show(button.dataset.view);
  show([...buttons].find(b=>document.getElementById(b.getAttribute("aria-controls"))?.open).dataset.view);
}

for (const group of document.querySelectorAll(".dentition")) {
  const form = group.closest("form");
  const stage = form.closest("details");
  const area = stage.querySelector("select[name=area]").form;
  group.hidden = false;
  function switchTeeth(primary) {
    for (const set of form.querySelectorAll(".jaws"))
      set.hidden = set.classList.contains("primary")!==primary;
    for (const button of group.children)
      button.setAttribute("aria-pressed",(button.dataset.set==="primary")===primary);
    if (form.elements.marker.value) {
      const chosen = form.querySelector("[name=tooth]:checked");
      if (chosen?.closest(".jaws").hidden) chosen.checked = false;
    }
    form.querySelector(".chart-scroll").scrollLeft = 0;
  }
  for (const button of group.children) button.onclick = () => switchTeeth(button.dataset.set==="primary");
  switchTeeth(false);
  function chooseSurface(event) {
    const side = event.target.closest("[data-side]");
    if (!side) return;
    event.preventDefault();
    area.elements.tooth.value = side.closest("[data-fdi]").dataset.fdi;
    area.elements.area.value = side.dataset.side;
    area.elements.finding.value = side.dataset.condition;
    area.closest("details").open = true;
    area.elements.finding.focus({preventScroll:true});
    area.scrollIntoView({block:"center"});
  }
  form.addEventListener("click",chooseSurface);
  form.addEventListener("keydown",event=>{
    if (event.key==="Enter" || event.key===" ") chooseSurface(event);
  });
}

const planner = document.querySelector("#chart-odontogram .planner");
if (planner) {
  const {targets,catalog} = planner.elements;
  const manual = planner.querySelector(".manual");
  const submit = planner.querySelector("[type=submit]");
  const preview = planner.querySelector(".selection");
  const arches = new Map();
  const teeth = new Set();
  const charts = [...document.querySelectorAll("#chart-odontogram select[name=marker]")];
  const buttons = planner.querySelectorAll("[data-target]");
  planner.querySelector(".targets").hidden = false;
  manual.open = !!targets.value;

  function renderTargets() {
    const group = arches.has("TOOTH_GROUP");
    const lines = manual.open ? targets.value.split("\n").map(s=>s.trim()).filter(Boolean)
      : group ? [[...teeth].join(", ")].filter(Boolean) : [...arches.values(), ...teeth];
    if (!manual.open) targets.value = lines.join("\n");
    preview.replaceChildren(...lines.map(line => {
      const chip = document.createElement("span");
      chip.className = "chip";
      chip.textContent = line;
      return chip;
    }));
    if (!lines.length) preview.textContent = preview.dataset.empty;
    submit.disabled = !catalog.value || !lines.length;
    for (const button of buttons) {
      button.disabled = manual.open;
      button.setAttribute("aria-pressed",arches.has(button.dataset.target));
    }
    for (const marker of charts) {
      if (marker.value) continue;
      for (const input of marker.form.querySelectorAll("[name=tooth]")) {
        input.disabled = manual.open;
        input.checked = teeth.has("R"+input.value);
      }
    }
  }
  for (const button of buttons) button.onclick = () => {
    const key = button.dataset.target;
    if (!arches.delete(key)) {
      if (key==="TOOTH_GROUP" || key==="ARCH_BOTH") arches.clear();
      else {
        arches.delete("ARCH_BOTH");
        arches.delete("TOOTH_GROUP");
      }
      arches.set(key,button.textContent);
    }
    renderTargets();
  };
  for (const marker of charts) {
    const form = marker.form;
    function switchMode() {
      const editing = !!marker.value;
      form.querySelector(".chart-hint").hidden = editing;
      form.querySelector(".marker-hint").hidden = !editing;
      for (const control of form.querySelectorAll(".save-marker,details")) control.hidden = !editing;
      for (const input of form.querySelectorAll("[name=tooth]")) {
        input.checked = false;
        input.disabled = false;
        input.type = editing ? "radio" : "checkbox";
        input.required = editing;
      }
      renderTargets();
    }
    marker.addEventListener("change",switchMode);
    form.addEventListener("change",event => {
      const input = event.target;
      if (input.name!=="tooth" || marker.value) return;
      const key = "R"+input.value;
      if (input.checked) teeth.add(key);
      else teeth.delete(key);
      renderTargets();
    });
    switchMode();
  }
  let draft = targets.value;
  manual.ontoggle = () => {
    if (manual.open && draft) targets.value = draft;
    if (!manual.open) draft = targets.value;
    renderTargets();
  };
  targets.oninput = catalog.onchange = renderTargets;
  renderTargets();
}

for (const editor of document.querySelectorAll("#progress .progress-editor")) {
  const row = editor.parentElement;
  const summary = row.querySelector("summary");
  const form = editor.querySelector("form");
  const {percent,previous} = form.elements;
  const modal = document.createElement("dialog");
  modal.setAttribute("aria-label",editor.querySelector("h3").textContent);
  const step = document.createElement("select");
  step.className = "step-choice";
  step.setAttribute("aria-label",summary.textContent.trim());
  step.add(new Option(previous.value+"%", ""));
  for (const option of percent.list.options) step.add(new Option(option.textContent,option.value));
  summary.querySelector(".meter").replaceChildren(step);
  const adjustment = [...document.querySelectorAll("#plans details")].find(item =>
    item.querySelector("[name=id]").value === form.elements.service.value);
  const discount = adjustment?.querySelector("[name=discount]");
  const cell = summary.querySelector(".discount");
  if (discount && cell) {
    const field = discount.cloneNode();
    field.removeAttribute("name");
    field.setAttribute("aria-label",cell.firstElementChild.textContent+" · "+editor.querySelector("p").textContent);
    cell.replaceChildren(cell.firstElementChild,field);
    field.onkeydown = event => {
      if (event.key==="Escape") field.value = discount.defaultValue;
      if (event.key==="Enter") { event.preventDefault(); field.blur(); }
    };
    field.onblur = () => {
      if (!field.checkValidity()) {
        field.reportValidity();
        field.value = discount.defaultValue;
      } else if (field.valueAsNumber !== Number(discount.defaultValue)) {
        discount.value = field.value;
        discount.form.requestSubmit(discount.form.querySelector("button[value=discount]"));
      }
    };
  }
  const cancelService = adjustment?.querySelector("button[value=cancel]");
  const remove = summary.querySelector(".service-action button");
  if (remove && cancelService) {
    remove.disabled = false;
    remove.onclick = event => {
      event.preventDefault();
      const check = cancelService.form.elements.confirm;
      if (window.confirm(check.parentElement.textContent+"?\n"+editor.querySelector("p").textContent)) {
        check.checked = true;
        cancelService.form.requestSubmit(cancelService);
      }
    };
  }
  row.append(modal);
  modal.append(editor);
  const cancel = editor.querySelector(".dismiss");
  cancel.hidden = false;
  cancel.onclick = () => { modal.close(); resetProgress(); };
  modal.oncancel = resetProgress;
  function resetProgress() {
    form.reset();
    step.selectedIndex = 0;
    row.open = false;
    step.focus({preventScroll:true});
  }
  function openProgress() {
    row.open = true;
    percent.value = step.value;
    modal.showModal();
  }
  step.onchange = () => { if (step.value) openProgress(); };
  summary.onclick = event => {
    if (event.target.closest("select,input,button")) return;
    event.preventDefault();
    openProgress();
  };
}

const filters = document.querySelector(".event-filters[data-local]");
if (filters) {
  const timeline = filters.parentElement;
  const days = [...timeline.querySelectorAll(".day")];
  const events = [...timeline.querySelectorAll("[data-event]")];
  const count = document.createElement("output");
  if (events.length) {
    filters.append(count);
    count.value = events.length+"/"+events.length;
    filters.onsubmit = event => {
      event.preventDefault();
      const kind = event.submitter.value;
      let visible = 0;
      for (const button of filters.querySelectorAll("button"))
        button.setAttribute("aria-pressed",button===event.submitter);
      for (const day of days) {
        day.hidden = true;
        for (let row=day.nextElementSibling; row?.dataset.event; row=row.nextElementSibling) {
          const key = row.dataset.event;
          row.hidden = !!kind && key!==kind && !(kind==="treatment" && ["service","progress"].includes(key));
          if (!row.hidden) { day.hidden = false; visible++; }
        }
      }
      count.value = visible+"/"+events.length;
      timeline.querySelector(".empty-filter").hidden = visible>0;
    };
  }
}

for (const entry of document.querySelectorAll(".new-patient,.new-service,.booking,.edit-patient,.new-entry")) {
  const trigger = document.createElement("button");
  const title = entry.querySelector("summary");
  trigger.type = "button";
  trigger.className = "entry-trigger";
  trigger.setAttribute("aria-haspopup","dialog");
  const label = title.textContent.trim();
  trigger.append(...title.childNodes);
  title.remove();
  const modal = document.createElement("dialog");
  modal.className = "entry";
  modal.setAttribute("aria-label",label);
  const heading = document.createElement("h2");
  heading.textContent = label;
  const close = document.createElement("button");
  close.className = "entry-close";
  close.type = "button";
  close.textContent = "×";
  close.setAttribute("aria-label",entry.dataset.dialog);
  close.onclick = () => modal.close();
  heading.append(close);
  modal.append(heading,...entry.childNodes);
  const booking = entry.classList.contains("booking");
  if (booking) {
    for (const form of modal.querySelectorAll('form[method=get]')) form.action="/schedule#booking";
  }
  trigger.onclick = () => modal.showModal();
  entry.replaceWith(trigger,modal);
  if (entry.classList.contains("edit-patient")) {
    modal.closest(".profile").querySelector(".profile-actions").append(trigger);
  }
  if (entry.open || (booking && location.hash==="#booking")) modal.showModal();
}
const account = document.querySelector(".account");
if (account) {
  document.addEventListener("click",event=>{
    if (!account.contains(event.target)) account.open = false;
  });
  document.addEventListener("keydown",event=>{
    if (event.key==="Escape" && account.open) {
      account.open = false;
      account.querySelector("summary").focus();
    }
  });
}
const calendar = document.querySelector(".calendar[data-today]");
if (calendar) {
  const {dateFrom,dateTo,patient} = calendar.elements;
  const range = key => {
    const first = new Date(calendar.dataset.today+"T00:00:00Z");
    const previous = key.endsWith("-prev");
    const last = new Date(first);
    if (key.startsWith("week")) {
      first.setUTCDate(first.getUTCDate()-(first.getUTCDay()+6)%7-(previous?7:0));
      last.setTime(first.getTime()+6*86400000);
    } else if (key.startsWith("month")) {
      first.setUTCMonth(first.getUTCMonth()-(previous?1:0),1);
      last.setTime(first.getTime());
      last.setUTCMonth(last.getUTCMonth()+1,0);
    }
    return [first,last].map(day=>day.toISOString().slice(0,10));
  };
  const presets = [...calendar.querySelectorAll("[data-range]")];
  const mark = selected => presets.forEach(el=>el.setAttribute("aria-pressed",String(el===selected)));
  for (const button of presets) {
    button.onclick = () => {
      const key = button.dataset.range;
      mark(button);
      if (key==="custom") return dateFrom.focus();
      // An unfiltered clinic day also includes visits still in progress overnight.
      [dateFrom.value,dateTo.value] = key==="today" && !patient.value ? ["",""] : range(key);
      calendar.requestSubmit();
    };
  }
  mark(presets.find(el=>range(el.dataset.range).join() === [dateFrom.value,dateTo.value].join()) || presets.at(-1));
  dateFrom.oninput = dateTo.oninput = () => mark(presets.at(-1));
  calendar.querySelector(".ranges").hidden = false;
}
for (const workspace of document.querySelectorAll(".workbench")) {
  const panels = [...workspace.querySelectorAll(":scope > [data-tab]")];
  const bar = document.createElement("div");
  bar.className = "workspace-tabs";
  bar.setAttribute("role","tablist");
  bar.setAttribute("aria-label",document.querySelector("main h1").textContent);
  const select = index => {
    panels.forEach((panel,i)=>{
      panel.hidden = i!==index;
      tabs[i].setAttribute("aria-selected",String(i===index));
      tabs[i].tabIndex = i===index ? 0 : -1;
    });
    const active=tabs[index];
    const left=active.getBoundingClientRect().left-bar.getBoundingClientRect().left;
    if (left<0) bar.scrollLeft+=left;
    else if (left+active.offsetWidth>bar.clientWidth) bar.scrollLeft+=left+active.offsetWidth-bar.clientWidth;
  };
  const tabs = panels.map((panel,i)=>{
    const tab = document.createElement("button");
    tab.type = "button";
    tab.className = "workspace-tab";
    tab.id = "tab-"+panel.id;
    tab.textContent = panel.dataset.tab;
    if (panel.dataset.count) {
      const count = document.createElement("span");
      count.textContent = panel.dataset.count;
      tab.append(count);
    }
    tab.setAttribute("role","tab");
    tab.setAttribute("aria-controls",panel.id);
    panel.setAttribute("role","tabpanel");
    panel.setAttribute("aria-labelledby",tab.id);
    panel.tabIndex = 0;
    tab.onclick = () => {
      select(i);
      history.replaceState(history.state,"","#"+panel.id);
    };
    tab.onkeydown = event => {
      const n = panels.length;
      const target = {ArrowRight:(i+1)%n,ArrowLeft:(i+n-1)%n,Home:0,End:n-1}[event.key];
      if (!Number.isInteger(target)) return;
      event.preventDefault();
      tabs[target].click();
      tabs[target].focus();
    };
    bar.append(tab);
    return tab;
  });
  workspace.prepend(bar);
  const restore = () => {
    const target = document.getElementById(location.hash.slice(1));
    const active = target?.closest("[data-tab]") || workspace.querySelector("[data-selected]");
    select(Math.max(0,panels.indexOf(active)));
    if (target?.id==="new-template") {
      target.open = true;
      target.scrollIntoView();
    }
  };
  restore();
  window.addEventListener("hashchange",restore);
}
