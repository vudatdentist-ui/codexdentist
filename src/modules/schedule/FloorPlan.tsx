import { createContext, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type PointerEvent, type ReactNode } from "react";
import Link from "@/shared/navigation/Link";
import { navigateTo } from "@/shared/navigation/router";
import { updateAppointmentStatusAction } from "@/spa/actions/schedule";
import type { Language } from "@/components/AppLanguage";
import { formatVnd, type Appointment } from "@/lib/data";
import { viewRoutes, type ViewKey } from "@/lib/permissions";
import type { ScheduleChairOption, ScheduleProviderOption } from "@/lib/schedule-types";
import { workspaceStories } from "@/workspaces/workspace-story";
import { layOut, minutesLate, minutesOver, nextInvitation, placePeople, type FloorLayout, type Spot } from "./floor-plan-model";

/** Each dentist keeps one colour for the day; it is the colour of the chair they are working at. */
const coats = ["#7fbbe6", "#f5c542", "#c3a4e0", "#86c9a2", "#f0a35e", "#9ed0d3", "#e6a0bd", "#c9c46a"];
const hair = ["#2b1a18", "#4a2b22", "#3a2320", "#5b5450"];
const clothes = ["#ffe3a1", "#b9daf3", "#e3d2f1", "#cfe0ee", "#f2d3de", "#d9d2cd"];
const pick = (list: string[], key: string) => list[[...key].reduce((sum, letter) => (sum * 31 + letter.charCodeAt(0)) >>> 0, 7) % list.length];

const words = {
  vi: {
    title: "Mặt bằng phòng khám", free: "Trống", busy: "Đang bận", waiting: "Đang chờ", nobodyWaiting: "Chưa có ai chờ", desk: "Quầy", nobodyPaying: "Không ai còn nợ tiền hôm nay",
    coming: "Sắp đến", nobodyComing: "Hôm nay không còn ai hẹn", left: "còn", minutes: (n: number) => `${n} phút`, over: (n: number) => `Quá ${n} phút`, late: (n: number) => `trễ ${n} phút`,
    booked: (time: string) => `hẹn ${time}`, nextVisit: "có hẹn", invite: (name: string) => `Mời ${name} vào`, unconfirmed: "chưa xác nhận", noChair: "chưa xếp ghế",
    all: (n: number) => `${n} người`, seat: (chair: string) => `Mời vào ${chair}`,
  },
  en: {
    title: "Clinic floor plan", free: "Free", busy: "Busy", waiting: "Waiting", nobodyWaiting: "Nobody is waiting", desk: "Desk", nobodyPaying: "Nobody owes money today",
    coming: "Coming", nobodyComing: "No more visits today", left: "left", minutes: (n: number) => `${n} min`, over: (n: number) => `${n} min over`, late: (n: number) => `${n} min late`,
    booked: (time: string) => `booked ${time}`, nextVisit: "next", invite: (name: string) => `Ask ${name} in`, unconfirmed: "not confirmed", noChair: "no chair yet",
    all: (n: number) => `${n} people`, seat: (chair: string) => `Seat in ${chair}`,
  },
};

/** The rest of the clinic behind the last door; people see the first four they may enter. */
const rooms: readonly ViewKey[] = ["inventory", "sterilization", "lab", "pharmacy", "crm", "forms", "employee-app", "patients"];

const lastWord = (name: string) => name.trim().split(/\s+/).pop() ?? name;
/** A name in two lines, breaking so that both are readable on a bib. */
function twoLines(name: string): [string, string] {
  const parts = name.trim().split(/\s+/);
  if (parts.length < 3) return [parts[0] ?? "", parts[1] ?? ""];
  const cut = parts.length > 3 || name.length > 15 ? parts.length - 2 : 1;
  return [parts.slice(0, cut).join(" "), parts.slice(cut).join(" ")];
}
function wrap(text: string, width: number): string[] {
  const lines: string[] = [""];
  for (const word of text.split(/\s+/)) {
    const line = `${lines[lines.length - 1]} ${word}`.trim();
    if (line.length > width && lines[lines.length - 1]) lines.push(word); else lines[lines.length - 1] = line;
  }
  return lines.length > 2 ? [lines[0], `${lines[1].slice(0, width - 1)}…`] : lines;
}

function Person({ x = 0, y = 0, coat, head, turn = 0, size = 1 }: { x?: number; y?: number; coat: string; head: string; turn?: number; size?: number }) {
  return <g transform={`translate(${x} ${y}) rotate(${turn}) scale(${size})`}>
    <rect x="-30" y="-15" width="60" height="31" rx="15.5" fill={coat} stroke="var(--ink)" strokeWidth="2.5" />
    <circle r="14.5" cy="-1" fill={head} /><path d="M-9 6A11 11 0 0 0 9 6Q0 12 -9 6" fill="#efc3a4" />
  </g>;
}

/** A drawing of the clinic for people who are only looking: nothing in it can be pressed. */
const PictureContext = createContext(false);

function Press({ label, onPress, className = "", children, ...rest }: { label: string; onPress: () => void; className?: string; children: ReactNode; "data-chair"?: string; onPointerDown?: (event: PointerEvent<SVGGElement>) => void }) {
  if (useContext(PictureContext)) return <g data-chair={rest["data-chair"]}>{children}</g>;
  return <g {...rest} role="button" tabIndex={0} aria-label={label} className={`plan-press ${className}`} onClick={onPress}
    onKeyDown={(event: KeyboardEvent) => { if (event.key === "Enter" || event.key === " ") { event.preventDefault(); onPress(); } }}>{children}</g>;
}

export function FloorPlan({ amountDue, appointments, canMutate, chairs, language, onBook, onOpen, permittedViews, picture = false, providers, now: fixedNow }: {
  amountDue?: Record<string, number>; appointments: Appointment[]; canMutate: boolean; chairs: ScheduleChairOption[]; language: Language;
  onBook?: (chairId: string) => void; onOpen: (appointmentId: string) => void; permittedViews?: ReadonlySet<ViewKey>; providers: ScheduleProviderOption[];
  /** Shows a fixed moment as an illustration. */
  picture?: boolean; now?: number;
}) {
  const text = words[language];
  const host = useRef<HTMLDivElement>(null);
  const svg = useRef<SVGSVGElement>(null);
  const [width, setWidth] = useState(1376);
  const [clock, setClock] = useState(() => Date.now());
  const [drag, setDrag] = useState<{ id: string; at: Spot | null; from: Spot } | null>(null);
  const dragged = useRef(false);
  const now = fixedNow ?? clock;
  useLayoutEffect(() => {
    const node = host.current;
    if (!node) return;
    const measure = () => setWidth(node.clientWidth || 1376);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(node);
    return () => observer.disconnect();
  }, []);
  useEffect(() => {
    if (fixedNow !== undefined) return;
    const timer = window.setInterval(() => setClock(Date.now()), 30_000);
    return () => window.clearInterval(timer);
  }, [fixedNow]);

  const people = useMemo(() => placePeople(appointments, chairs, amountDue), [appointments, chairs, amountDue]);
  const invitation = canMutate || picture ? nextInvitation(people) : null;
  const L = layOut(width, chairs.length, people.waiting.length, people.paying.length, people.coming.length);
  // Only the dentists who see somebody today take a colour, so the first ones stay the easiest to tell apart.
  const today = providers.filter(provider => appointments.some(item => item.providerId === provider.id));
  const coatOf = (providerId?: string) => coats[Math.max(0, today.findIndex(provider => provider.id === providerId)) % coats.length];
  const chairName = (id?: string | null) => chairs.find(chair => chair.id === id)?.name ?? text.noChair;

  // People walk to where they are now: only after something changed, and never when motion is unwelcome.
  const spots = new Map<string, Spot & { foot?: number }>();
  people.chairs.forEach((item, index) => { const room = L.room(index); if (item.now) spots.set(item.now.id, { x: room.x, y: room.y + 112 * L.scale, foot: room.y + L.roomHeight }); });
  people.waiting.forEach((item, index) => { const seat = L.seat(index); spots.set(item.id, { x: seat.x + 46, y: seat.y + 48 }); });
  people.paying.forEach((item, index) => { const place = L.queue(index); spots.set(item.id, { x: place.x + 30, y: place.y }); });
  people.coming.forEach(item => spots.set(item.id, { x: L.door.x, y: L.door.y + 34 }));
  const before = useRef<{ spots: typeof spots; size: string } | null>(null);
  const size = `${L.W}x${L.H}x${L.columns}`;
  useLayoutEffect(() => {
    const last = before.current;
    before.current = { spots, size };
    if (!last || last.size.split("x")[0] !== String(L.W) || !svg.current || window.matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    for (const [id, to] of spots) {
      const from = last.spots.get(id);
      const node = svg.current.querySelector<SVGGElement>(`[data-person="${CSS.escape(id)}"]`);
      if (!from || !node || (Math.abs(from.x - to.x) < 2 && Math.abs(from.y - to.y) < 2)) continue;
      const hall = L.hall + 24, way: Spot[] = [from];
      if (from.foot) way.push({ x: from.x, y: from.foot + 10 });
      if (from.foot || to.foot) way.push({ x: from.x, y: Math.max(hall, from.foot ?? 0) }, { x: to.x, y: Math.max(hall, to.foot ?? 0) });
      way.push(to);
      let length = 0;
      const steps = way.map((spot, index) => { if (index) length += Math.hypot(spot.x - way[index - 1].x, spot.y - way[index - 1].y); return length; });
      node.animate(way.map((spot, index) => ({ transform: `translate(${spot.x - to.x}px, ${spot.y - to.y}px)`, offset: length ? steps[index] / length : index })), { duration: Math.min(1700, 420 + length * 1.5), easing: "ease-in-out" });
    }
  });

  function move(appointment: Appointment, status: "IN_CHAIR" | "COMPLETED", chairId?: string) {
    const form = new FormData();
    form.set("appointmentId", appointment.id); form.set("patientId", appointment.patientId); form.set("status", status);
    if (chairId) form.set("chairId", chairId);
    void updateAppointmentStatusAction(form);
  }
  const open = (id: string) => { if (!dragged.current) onOpen(id); };

  function startDrag(event: PointerEvent<SVGGElement>, appointment: Appointment) {
    dragged.current = false;
    if (event.pointerType !== "mouse" || event.button || !canMutate) return;
    setDrag({ id: appointment.id, at: null, from: { x: event.clientX, y: event.clientY } });
  }
  function moveDrag(event: PointerEvent<SVGSVGElement>) {
    if (!drag || !svg.current) return;
    if (!drag.at && Math.hypot(event.clientX - drag.from.x, event.clientY - drag.from.y) < 7) return;
    const matrix = svg.current.getScreenCTM();
    if (!matrix) return;
    dragged.current = true;
    const at = new DOMPoint(event.clientX, event.clientY).matrixTransform(matrix.inverse());
    setDrag({ ...drag, at: { x: at.x, y: at.y } });
  }
  function endDrag(event: PointerEvent<SVGSVGElement>) {
    if (!drag) return;
    const held = drag; setDrag(null);
    if (!held.at) return;
    window.setTimeout(() => { dragged.current = false; });
    const appointment = people.waiting.find(item => item.id === held.id);
    const chairId = document.elementFromPoint(event.clientX, event.clientY)?.closest<SVGGElement>("[data-chair]")?.dataset.chair;
    if (appointment && chairId && !people.chairs.find(item => item.chair.id === chairId)?.now) move(appointment, "IN_CHAIR", chairId);
  }
  const held = drag?.at ? people.waiting.find(item => item.id === drag.id) : undefined;
  const money = Boolean(amountDue);

  return <PictureContext.Provider value={picture}><div className="floor-plan" ref={host}>
    <svg ref={svg} viewBox={`0 0 ${L.W} ${L.H}`} role={picture ? "img" : "group"} aria-label={text.title} onPointerMove={moveDrag} onPointerUp={endDrag} onPointerLeave={() => setDrag(null)}
      style={L.wide && !picture ? { height: `min(${(L.H / L.W) * width}px, max(560px, calc(100dvh - 150px)))` } : undefined}>
      {Array.from({ length: L.rows * L.columns }, (_, index) => { const room = L.room(index); return <rect key={index} x={room.x - L.cell / 2} y={room.y} width={L.cell + 1} height={L.roomHeight + 1} fill={index < chairs.length ? "var(--surface)" : "var(--teal-soft)"} />; })}
      {people.chairs.map((item, index) => <ChairRoom key={item.chair.id} L={L} index={index} item={item} now={now} text={text} coat={coatOf(item.now?.providerId)} target={Boolean(held) && !item.now}
        onPress={() => item.now ? open(item.now.id) : onBook ? onBook(item.chair.id) : item.next && open(item.next.id)} />)}
      <Doors L={L} index={chairs.length} language={language} permittedViews={permittedViews} />
      <Walls L={L} chairs={chairs.length} />

      <text className="sign" x={L.wide ? L.door.x + 74 : L.W - L.pad - 14} y={L.wide ? L.wall - 24 : L.hall + 46} fontSize="26" textAnchor={L.wide ? "start" : "end"}>{text.waiting}</text>
      {Array.from({ length: L.perRow * L.seatRows }, (_, index) => {
        const seat = L.seat(index), visitor = people.waiting[index], late = visitor ? minutesLate(visitor, now) : 0;
        const bench = <><rect x={seat.x} y={seat.y} width="92" height="72" rx="14" fill={visitor ? "var(--surface)" : "var(--teal-soft)"} stroke="var(--ink)" strokeWidth="2.5" /><path d={`M${seat.x} ${seat.y + 18}h92`} stroke="var(--ink)" strokeWidth="2.5" /></>;
        if (!visitor) return <g key={`seat-${index}`}>{bench}</g>;
        return <Press key={visitor.id} className={canMutate ? "can-carry" : ""} label={`${visitor.patient}, ${text.booked(visitor.time)}, ${visitor.procedure}`} onPress={() => open(visitor.id)} onPointerDown={event => startDrag(event, visitor)}>
          <rect className="hit" x={seat.x - 10} y={seat.y - 8} width={L.seatWidth - 6} height="152" />{bench}
          <g data-person={visitor.id} opacity={held?.id === visitor.id ? 0 : 1}><Person x={seat.x + 46} y={seat.y + 48} coat={pick(clothes, visitor.patientId)} head={pick(hair, visitor.patientId)} /></g>
          <text className="sign" x={seat.x} y={seat.y + 96} fontSize={visitor.patient.length > 15 ? 18 : 20}>{visitor.patient}</text>
          <text x={seat.x} y={seat.y + 116}>{lastWord(visitor.provider)}, {chairName(visitor.chairId)}</text>
          {late > 15 ? <><rect x={seat.x} y={seat.y + 122} width={text.minutes(late).length * 9 + 18} height="25" fill="var(--rose)" /><text className="sign light" x={seat.x + 9} y={seat.y + 140.5} fontSize="17">{text.minutes(late)}</text></>
            : <text className="strong" x={seat.x} y={seat.y + 137}>{text.booked(visitor.time)}</text>}
        </Press>;
      })}
      {invitation && !held && <Invitation L={L} seat={people.waiting.indexOf(invitation.appointment)} chair={chairs.findIndex(chair => chair.id === invitation.chairId)}
        label={text.invite(lastWord(invitation.appointment.patient))} description={`${text.seat(chairName(invitation.chairId))}: ${invitation.appointment.patient}`} onPress={() => move(invitation.appointment, "IN_CHAIR", invitation.chairId)} />}

      {money && <>
        <Person x={L.desk.x + L.desk.w - 54} y={L.desk.y - 30} coat="#f3e3df" head="#2b1a18" />
        <rect x={L.desk.x} y={L.desk.y} width={L.desk.w} height="44" fill="var(--ink)" /><text className="sign light" x={L.desk.x + 18} y={L.desk.y + 31} fontSize="24">{text.desk}</text>
        {people.paying.length === 0 && <text x={L.desk.x + 18} y={L.desk.y + 84}>{text.nobodyPaying}</text>}
        {people.paying.map((visitor, index) => { const place = L.queue(index), owed = formatVnd(amountDue?.[visitor.patientId] ?? 0);
          return <Press key={visitor.id} label={`${visitor.patient}, ${owed}`} onPress={() => { if (!dragged.current) navigateTo(`/billing?patientId=${encodeURIComponent(visitor.patientId)}`); }}>
            <rect className="hit" x={place.x - 8} y={place.y - 22} width="160" height="92" />
            <g data-person={visitor.id}><Person x={place.x + 30} y={place.y} coat={pick(clothes, visitor.patientId)} head={pick(hair, visitor.patientId)} turn={180} /></g>
            <text className="sign" x={place.x} y={place.y + 42} fontSize={visitor.patient.length > 15 ? 17 : 19}>{visitor.patient}</text><text className="strong" x={place.x} y={place.y + 62} fontSize="16">{owed}</text>
          </Press>; })}
      </>}

      <text className="sign" x={L.pad} y={L.wall + (L.wide ? 66 : 52)} fontSize="26">{text.coming}</text>
      {people.coming.length > L.shown && <text x={L.wide ? L.pad : L.W - L.pad} y={L.wall + (L.wide ? 88 : 50)} textAnchor={L.wide ? "start" : "end"}>{text.all(people.coming.length)}</text>}
      {people.coming.length === 0 && <text x={L.wide ? 190 : L.pad} y={L.wall + (L.wide ? 64 : 96)}>{text.nobodyComing}</text>}
      {people.coming.slice(0, L.shown).map((visitor, index) => { const place = L.street(index), late = minutesLate(visitor, now), sure = visitor.status === "Confirmed";
        const state = late > 0 ? text.late(late) : sure ? chairName(visitor.chairId) : text.unconfirmed;
        return <Press key={visitor.id} label={`${visitor.time} ${visitor.patient}, ${state}`} onPress={() => open(visitor.id)}>
          <rect className="hit" x={place.x - 6} y={place.y - 22} width={L.phone ? 390 : 226} height={L.phone ? 50 : 76} />
          <g data-person={visitor.id}><circle cx={place.x + 14} cy={place.y} r="13" fill={sure ? pick(hair, visitor.patientId) : "none"} stroke="var(--ink)" strokeWidth="2.5" strokeDasharray={sure ? undefined : "4 4"} /></g>
          <text className="sign" x={place.x + 36} y={place.y + 7} fontSize="21">{visitor.time}</text>
          <text className="strong" x={place.x + (L.phone ? 104 : 36)} y={place.y + (L.phone ? 6 : 28)}>{visitor.patient}</text>
          <text x={place.x + (L.phone ? 390 : 36)} y={place.y + (L.phone ? 6 : 47)} textAnchor={L.phone ? "end" : "start"}>{state}</text>
        </Press>; })}
      {held && drag?.at && <g pointerEvents="none"><Person x={drag.at.x} y={drag.at.y} coat={pick(clothes, held.patientId)} head={pick(hair, held.patientId)} size={1.25} /></g>}
    </svg>
    {people.waiting.length === 0 && people.chairs.every(item => !item.now) && people.coming.length === 0 && <p className="visually-hidden">{text.nobodyWaiting}</p>}
  </div></PictureContext.Provider>;
}

type Words = (typeof words)[Language];
function ChairRoom({ L, index, item, now, text, coat, target, onPress }: { L: FloorLayout; index: number; item: ReturnType<typeof placePeople>["chairs"][number]; now: number; text: Words; coat: string; target: boolean; onPress: () => void }) {
  const { x, y } = L.room(index), visit = item.now, busy = !visit && item.chair.operationalStatus === "BUSY";
  const over = visit ? minutesOver(visit, now) : 0, half = L.cell / L.scale / 2;
  const [first, second] = visit ? twoLines(visit.patient) : ["", ""], letters = Math.min(23, (23 * 12.5) / Math.max(first.length, second.length, 1));
  const state = !visit ? (busy ? text.busy : text.free) : over > 0 ? text.over(over) : `${text.left} ${text.minutes(-over)}`;
  return <g transform={`translate(${x} ${y}) scale(${L.scale})`}>
    <Press data-chair={item.chair.id} className={target ? "is-target" : ""} label={[item.chair.name, visit?.patient, visit?.procedure, state].filter(Boolean).join(", ")} onPress={onPress}>
      <rect className="hit" x={8 - half} y="6" width={half * 2 - 16} height="418" />
      <text className="sign" x={14 - half} y="34" fontSize="24">{item.chair.name}</text>
      <g stroke="var(--ink)" strokeWidth="2.5" fill="var(--surface)"><rect x="-108" y="196" width="34" height="78" rx="9" /><circle cx="-91" cy="218" r="11" /><path d="M36 330Q92 330 92 292" fill="none" /><rect x="72" y="234" width="34" height="58" rx="7" /><path d="M81 244v36M89 244v36M97 244v36" strokeWidth="3" /></g>
      <g stroke="var(--ink)" strokeWidth="2.5" fill={visit ? coat : "#dcd3ce"}><rect x="-24" y="88" width="48" height="44" rx="17" /><path d="M-46 146Q-50 124 -26 124H26Q50 124 46 146L42 290Q42 312 34 330L28 388Q26 402 12 402H-12Q-26 402 -28 388L-34 330Q-42 312 -42 290Z" /><path d="M-42 288Q0 304 42 288" fill="none" /></g>
      {!visit && <text className="sign" x="0" y="232" fontSize={busy ? 20 : 26} textAnchor="middle">{busy ? text.busy : text.free}</text>}
      {!visit && item.next && <><text y="344" textAnchor="middle" fontSize="14">{text.nextVisit}</text><text className="sign" y="368" textAnchor="middle" fontSize="20">{item.next.time}</text></>}
      {visit && <>
        <Person y={62} coat={coat} head={pick(hair, visit.providerId ?? visit.provider)} turn={180} /><text className="strong" x="42" y="56">{lastWord(visit.provider)}</text>
        <g data-person={visit.id}>
          <circle cy="112" r="17" fill={pick(hair, visit.patientId)} /><ellipse cy="118" rx="12.5" ry="15" fill="#efc3a4" /><path d="M-13 132Q-34 130 -50 146M13 132Q34 130 50 146" fill="none" stroke="var(--ink)" strokeWidth="2" />
          <path d="M-50 142H50L64 156V262H-64V156Z" fill="#fff" stroke="var(--ink)" strokeWidth="2.5" /><path d="M-57 138h13v11h-13zM44 138h13v11h-13z" fill="var(--ink)" />
          <text className="sign" y="182" textAnchor="middle" fontSize={letters}>{first}</text><text className="sign" y="206" textAnchor="middle" fontSize={letters}>{second}</text>
          {wrap(visit.procedure, 18).map((line, row) => <text key={row} y={228 + row * 17} textAnchor="middle" fontSize="14">{line}</text>)}
        </g>
        {over > 0 ? <><rect x="-62" y="344" width="124" height="30" fill="var(--rose)" /><text className="sign light" y="365" textAnchor="middle" fontSize="18">{text.over(over)}</text></>
          : <><text y="350" textAnchor="middle">{text.left}</text><text className="sign" y="376" textAnchor="middle" fontSize="25">{-over}’</text></>}
      </>}
    </Press>
  </g>;
}

function Doors({ L, index, language, permittedViews }: { L: FloorLayout; index: number; language: Language; permittedViews?: ReadonlySet<ViewKey> }) {
  const picture = useContext(PictureContext);
  const open = rooms.filter(view => picture || permittedViews?.has(view)).slice(0, 4), room = L.room(index), height = L.roomHeight / Math.max(open.length, 1), left = room.x - L.cell / 2;
  return <>{open.map((view, place) => { const top = room.y + place * height, lines = wrap(workspaceStories[view].label[language], Math.floor(L.cell / 13));
    const name = <>
      <rect className="hit" x={left + 6} y={top + 6} width={L.cell - 12} height={height - 12} />
      {lines.map((line, row) => <text className="sign" key={row} x={left + 20} y={top + height / 2 + 8 + (row - (lines.length - 1) / 2) * 26} fontSize="23">{line}</text>)}
      {place > 0 && <path d={`M${left} ${top}H${room.x - 40}M${room.x + 40} ${top}H${left + L.cell}`} stroke="var(--ink)" strokeWidth="12" strokeLinecap="square" />}
    </>;
    return picture ? <g key={view}>{name}</g> : <Link key={view} href={viewRoutes[view]} className="plan-press" aria-label={workspaceStories[view].label[language]}>{name}</Link>; })}</>;
}

function Walls({ L, chairs }: { L: FloorLayout; chairs: number }) {
  const right = L.W - L.pad;
  let path = `M${L.pad} ${L.top}H${right}V${L.wall}H${L.pad + 144}M${L.pad + 32} ${L.wall}H${L.pad}V${L.top}`;
  for (let index = 0; index < L.rows * L.columns; index++) {
    const room = L.room(index), left = room.x - L.cell / 2, end = room.x + L.cell / 2, foot = room.y + L.roomHeight;
    // Two chairs share a surgery; the rooms behind the last door stand on their own.
    if (room.column < L.columns - 1 && (index % 2 === 1 || index + 1 >= chairs) && index + 1 <= chairs) path += `M${end} ${room.y}V${foot}`;
    path += index <= chairs ? `M${left} ${foot}H${room.x - 44}M${room.x + 44} ${foot}H${end}` : `M${left} ${foot}H${end}`;
  }
  const { x, y } = L.door;
  return <><path d={path} fill="none" stroke="var(--ink)" strokeWidth="12" strokeLinecap="square" />
    <path d={`M${x - 56} ${y}V${y - 56}M${x + 56} ${y}V${y - 56}`} stroke="var(--ink)" strokeWidth="5" />
    <path d={`M${x - 56} ${y - 56}A56 56 0 0 1 ${x} ${y - 6}M${x + 56} ${y - 56}A56 56 0 0 0 ${x} ${y - 6}`} fill="none" stroke="var(--ink)" strokeWidth="2" /></>;
}

/** The red way from the bench to the free chair; pressing the sign seats the person. */
function Invitation({ L, seat, chair, label, description, onPress }: { L: FloorLayout; seat: number; chair: number; label: string; description: string; onPress: () => void }) {
  if (seat < 0 || chair < 0) return null;
  const from = L.seat(seat), room = L.room(chair), wide = label.length * 10.6 + 34;
  const sign = (x: number, y: number) => <Press label={description} className="plan-invite" onPress={onPress}><rect x={x - wide / 2} y={y - 22} width={wide} height="44" fill="var(--rose)" /><text className="sign light" x={x} y={y + 7} fontSize="20" textAnchor="middle">{label}</text></Press>;
  // Too far to draw a way there: the sign hangs on the chair.
  if (room.row < L.rows - 1) return sign(room.x, room.y + 290 * L.scale);
  const y = L.hall + (L.phone ? 84 : 40), foot = room.y + 412 * L.scale, front = seat < L.perRow, aisle = from.x + L.seatWidth - 12, start = front ? from.x + 80 : aisle;
  const turn = room.x > start ? -24 : 24, gap = Math.abs(room.x - start) > wide + 90;
  const middle = gap ? (start + room.x) / 2 : room.x > L.W / 2 ? room.x - wide / 2 - 30 : Math.max(room.x, start) + wide / 2 + 22;
  return <>
    <path d={`M${front ? `${start} ${from.y - 4}` : `${from.x + 98} ${from.y + 30}H${aisle}`}V${y}H${room.x + turn}Q${room.x} ${y} ${room.x} ${y - 24}V${foot + 6}`} fill="none" stroke="var(--rose)" strokeWidth="5" strokeDasharray="1 13" strokeLinecap="round" strokeLinejoin="round" />
    <path d={`M${room.x - 14} ${foot + 24}L${room.x} ${foot + 4}L${room.x + 14} ${foot + 24}`} fill="none" stroke="var(--rose)" strokeWidth="5" strokeLinecap="round" />
    {sign(Math.min(Math.max(middle, L.pad + wide / 2 + 12), L.W - L.pad - wide / 2 - 12), y)}
  </>;
}
