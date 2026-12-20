// Reads a calendar in the iCal format: the events between two moments, with the ones that repeat
// worked out.

const DAY = 86_400_000;
const WEEKDAYS = ['SU', 'MO', 'TU', 'WE', 'TH', 'FR', 'SA'];

/** Microsoft's names for time zones, which its calendars use, for the common ones. */
const ZONES = {
  'GMT Standard Time': 'Europe/London', 'Greenwich Standard Time': 'Atlantic/Reykjavik', 'W. Europe Standard Time': 'Europe/Berlin', 'Romance Standard Time': 'Europe/Paris',
  'Central Europe Standard Time': 'Europe/Budapest', 'Central European Standard Time': 'Europe/Warsaw', 'FLE Standard Time': 'Europe/Helsinki', 'GTB Standard Time': 'Europe/Bucharest',
  'Russian Standard Time': 'Europe/Moscow', 'Turkey Standard Time': 'Europe/Istanbul', 'Israel Standard Time': 'Asia/Jerusalem', 'Arabian Standard Time': 'Asia/Dubai', 'India Standard Time': 'Asia/Kolkata',
  'China Standard Time': 'Asia/Shanghai', 'Singapore Standard Time': 'Asia/Singapore', 'Tokyo Standard Time': 'Asia/Tokyo', 'Korea Standard Time': 'Asia/Seoul', 'AUS Eastern Standard Time': 'Australia/Sydney',
  'E. Australia Standard Time': 'Australia/Brisbane', 'New Zealand Standard Time': 'Pacific/Auckland', 'Eastern Standard Time': 'America/New_York', 'Central Standard Time': 'America/Chicago',
  'Mountain Standard Time': 'America/Denver', 'US Mountain Standard Time': 'America/Phoenix', 'Pacific Standard Time': 'America/Los_Angeles', 'Alaskan Standard Time': 'America/Anchorage',
  'Hawaiian Standard Time': 'Pacific/Honolulu', 'Atlantic Standard Time': 'America/Halifax', 'E. South America Standard Time': 'America/Sao_Paulo', 'South Africa Standard Time': 'Africa/Johannesburg',
};

const clocks = new Map();

/** What reads the clock in a time zone, or null for one that isn't known. */
function clock(zone) {
  if (!clocks.has(zone)) {
    let made = null;
    for (const name of [zone, ZONES[zone]]) {
      if (!name || made) continue;
      try {
        made = new Intl.DateTimeFormat('en-US', { timeZone: name, hourCycle: 'h23', year: 'numeric', month: 'numeric', day: 'numeric', hour: 'numeric', minute: 'numeric', second: 'numeric' });
      } catch {}
    }
    clocks.set(zone, made);
  }
  return clocks.get(zone);
}

/** The moment a clock in `zone` shows `wall`, a time written as though it were UTC. */
function moment(wall, zone) {
  if (zone === 'UTC') return wall;
  const reader = zone && clock(zone);
  if (!reader) {
    // No zone, or one nobody knows: the time on this PC's own clock.
    const at = new Date(wall);
    return new Date(at.getUTCFullYear(), at.getUTCMonth(), at.getUTCDate(), at.getUTCHours(), at.getUTCMinutes(), at.getUTCSeconds()).getTime();
  }
  const shows = (time) => {
    const part = Object.fromEntries(reader.formatToParts(time).map(({ type, value }) => [type, Number(value)]));
    return Date.UTC(part.year, part.month - 1, part.day, part.hour, part.minute, part.second);
  };
  let time = wall - (shows(wall) - wall);
  time += wall - shows(time);
  return time;
}

const unescape = (text) => text.replace(/\\([nN,;\\])/g, (_, letter) => (letter === 'n' || letter === 'N' ? '\n' : letter));

/** One line: its name, its parameters and its value. */
function line(text) {
  // A parameter in quotes may have a colon in it.
  let quoted = false;
  let at = 0;
  for (; at < text.length; at++) {
    if (text[at] === '"') quoted = !quoted;
    else if (text[at] === ':' && !quoted) break;
  }
  const [name, ...rest] = text.slice(0, at).match(/(?:[^";]|"[^"]*")+/g) ?? [''];
  const params = Object.fromEntries(rest.map((each) => {
    const cut = each.indexOf('=');
    return [each.slice(0, cut).toUpperCase(), each.slice(cut + 1).replace(/^"|"$/g, '')];
  }));
  return { name: name.toUpperCase(), params, value: text.slice(at + 1) };
}

/** A date or a time: { wall, zone, day }, with `day` true for a date alone. */
function stamp({ params, value }) {
  const found = /^(\d{4})(\d\d)(\d\d)(?:T(\d\d)(\d\d)(\d\d)?(Z)?)?/.exec(value.trim());
  if (!found) return null;
  const [, year, month, date, hour, minute, second, utc] = found;
  return { wall: Date.UTC(+year, month - 1, +date, +(hour ?? 0), +(minute ?? 0), +(second ?? 0)), zone: utc ? 'UTC' : params.TZID ?? '', day: hour === undefined };
}

const timeOf = (at) => moment(at.wall, at.day ? '' : at.zone);

/** A length of time such as `PT1H30M`, in ms. */
function length(text) {
  const found = /^([+-])?P(?:(\d+)W)?(?:(\d+)D)?(?:T(?:(\d+)H)?(?:(\d+)M)?(?:(\d+)S)?)?/.exec(text ?? '');
  if (!found) return 0;
  const [, sign, weeks, days, hours, minutes, seconds] = found;
  const total = (+(weeks ?? 0) * 7 + +(days ?? 0)) * DAY + (+(hours ?? 0) * 3600 + +(minutes ?? 0) * 60 + +(seconds ?? 0)) * 1000;
  return sign === '-' ? -total : total;
}

/** The days a rule falls on, in order, from the day it starts, each as midnight UTC, with null
 *  for a turn with none in it. With no count to keep, it begins near `from`. */
function* days(rule, start, from) {
  const first = Math.floor(start / DAY) * DAY;
  const began = new Date(first);
  const every = Math.max(1, Number(rule.INTERVAL) || 1);
  const numbers = (text) => (text ? text.split(',').map(Number) : null);
  const named = rule.BYDAY?.split(',').map((each) => {
    const [, nth, day] = /^([+-]?\d+)?([A-Z]{2})$/.exec(each.trim()) ?? [];
    return { nth: Number(nth ?? 0), day: WEEKDAYS.indexOf(day) };
  }).filter((each) => each.day >= 0);
  const months = numbers(rule.BYMONTH);
  const dates = numbers(rule.BYMONTHDAY);
  const places = numbers(rule.BYSETPOS);
  const skip = (size) => (rule.COUNT ? 0 : Math.max(0, Math.floor((from - first) / size / every) - 1));
  const inMonth = (time) => !months || months.includes(new Date(time).getUTCMonth() + 1);

  const ofMonth = (year, month) => {
    const last = new Date(Date.UTC(year, month + 1, 0)).getUTCDate();
    let found = [];
    if (dates) found = dates.map((date) => (date < 0 ? last + 1 + date : date)).filter((date) => date >= 1 && date <= last);
    else if (!named && began.getUTCDate() <= last) found = [began.getUTCDate()];
    if (named) {
      const fits = named.flatMap(({ nth, day }) => {
        const all = [];
        for (let date = 1; date <= last; date++) if (new Date(Date.UTC(year, month, date)).getUTCDay() === day) all.push(date);
        return nth ? [all.at(nth > 0 ? nth - 1 : nth)] : all;
      }).filter(Boolean);
      found = dates ? found.filter((date) => fits.includes(date)) : fits;
    }
    return [...new Set(found)].sort((a, b) => a - b).map((date) => Date.UTC(year, month, date));
  };
  const picked = (set) => (places ? places.map((place) => set.at(place > 0 ? place - 1 : place)).filter((each) => each !== undefined).sort((a, b) => a - b) : set);

  for (let step = 0; step < 20_000; step++) {
    let set = [];
    if (rule.FREQ === 'DAILY') {
      const day = first + (skip(DAY) + step) * every * DAY;
      if (inMonth(day) && (!named || named.some((each) => each.day === new Date(day).getUTCDay())) && (!dates || dates.includes(new Date(day).getUTCDate()))) set = [day];
    } else if (rule.FREQ === 'WEEKLY') {
      const monday = Math.max(0, WEEKDAYS.indexOf(rule.WKST ?? 'MO'));
      const week = first - ((began.getUTCDay() - monday + 7) % 7) * DAY + (skip(7 * DAY) + step) * every * 7 * DAY;
      const wanted = named ? named.map((each) => each.day) : [began.getUTCDay()];
      for (let day = 0; day < 7; day++) if (wanted.includes((monday + day) % 7) && inMonth(week + day * DAY)) set.push(week + day * DAY);
    } else if (rule.FREQ === 'MONTHLY') {
      const month = began.getUTCMonth() + (skip(31 * DAY) + step) * every;
      const year = began.getUTCFullYear() + Math.floor(month / 12);
      if (inMonth(Date.UTC(year, month % 12, 1))) set = picked(ofMonth(year, month % 12));
    } else if (rule.FREQ === 'YEARLY') {
      const year = began.getUTCFullYear() + (skip(366 * DAY) + step) * every;
      set = picked((months ?? [began.getUTCMonth() + 1]).flatMap((month) => ofMonth(year, month - 1)).sort((a, b) => a - b));
    } else return;
    set = set.filter((day) => day >= first);
    if (!set.length) yield null;
    yield* set;
  }
}

/** A link to the meeting itself, if the event has one. */
function meeting(event) {
  const said = event['X-GOOGLE-CONFERENCE'] ?? event['X-MICROSOFT-SKYPETEAMSMEETINGURL'];
  if (/^https:\/\//.test(said ?? '')) return said;
  const all = `${event.LOCATION ?? ''}\n${event.DESCRIPTION ?? ''}`;
  return /https:\/\/(?:meet\.google\.com\/[a-z-]+|(?:[\w-]+\.)?zoom\.us\/(?:j|my|w)\/[^\s<>"]+|teams\.(?:microsoft|live)\.com\/(?:l\/meetup-join|meet)\/[^\s<>"]+|[\w-]+\.webex\.com\/[^\s<>"]+|whereby\.com\/[^\s<>"]+)/i.exec(all)?.[0] ?? '';
}

/** Where Google shows one of its own events. Its address there is made of the event's name and
 *  the calendar's. */
function page(event, uid, start, address) {
  if (/^https?:\/\//.test(event.URL ?? '')) return event.URL;
  const calendar = /^https:\/\/calendar\.google\.com\/calendar\/ical\/([^/]+)\//.exec(address)?.[1];
  if (!calendar || !uid.endsWith('@google.com')) return '';
  const stamp = new Date(start).toISOString().replace(/[-:]|\.\d+/g, '');
  const name = uid.slice(0, -'@google.com'.length) + (event.RRULE || event['RECURRENCE-ID'] ? `_${stamp}` : '');
  const short = decodeURIComponent(calendar).replace(/@group\.calendar\.google\.com$/, '@g').replace(/@group\.v\.calendar\.google\.com$/, '@v').replace(/@gmail\.com$/, '@m');
  return `https://calendar.google.com/calendar/event?eid=${btoa(`${name} ${short}`).replace(/=+$/, '')}`;
}

/** The events of `text` that are on at some point between `from` and `to`. */
export function events(text, from, to, address = '') {
  // A long line is folded onto the next, which then starts with a space.
  const unfolded = text.replace(/\r?\n[ \t]/g, '');
  const over = new Date(from - 2 * DAY).toISOString().slice(0, 10).replace(/-/g, '');
  const plain = [];
  const masters = [];
  const moved = new Map();
  for (const [, block] of unfolded.matchAll(/BEGIN:VEVENT\r?\n([\s\S]*?)END:VEVENT/g)) {
    // Most of a calendar is the past. What's over and doesn't repeat isn't read any further.
    if (!/^(?:RRULE|RDATE|RECURRENCE-ID|DURATION)/m.test(block)) {
      const ends = /^DTEND[^\n]*:(\d{8})/m.exec(block)?.[1] ?? /^DTSTART[^\n]*:(\d{8})/m.exec(block)?.[1];
      if (ends && ends < over) continue;
    }
    const event = { gone: [] };
    // A reminder inside the event has lines of its own by the same names.
    for (const each of block.replace(/BEGIN:VALARM[\s\S]*?END:VALARM\r?\n?/g, '').split(/\r?\n/)) {
      if (!each) continue;
      const read = line(each);
      const stamps = () => read.value.split(',').map((value) => stamp({ ...read, value })).filter(Boolean);
      if (read.name === 'EXDATE') event.gone.push(...stamps());
      else if (read.name === 'RDATE') (event.extra ??= []).push(...stamps());
      else if (['DTSTART', 'DTEND', 'RECURRENCE-ID'].includes(read.name)) event[read.name] = stamp(read);
      else event[read.name] ??= unescape(read.value);
    }
    if (!event.DTSTART) continue;
    if (event['RECURRENCE-ID']) {
      if (!moved.has(event.UID)) moved.set(event.UID, new Set());
      moved.get(event.UID).add(timeOf(event['RECURRENCE-ID']));
      plain.push(event);
    } else if (event.RRULE || event.extra) masters.push(event);
    else plain.push(event);
  }

  const found = [];
  const add = (event, wall) => {
    if (event.STATUS === 'CANCELLED') return;
    const start = timeOf({ ...event.DTSTART, wall });
    // How long it lasts is counted on the clock, so a day with the hour changing in it still
    // ends when it says.
    const lasts = event.DTEND ? event.DTEND.wall - event.DTSTART.wall : length(event.DURATION) || (event.DTSTART.day ? DAY : 0);
    const end = event.DTEND && event.DTEND.zone !== event.DTSTART.zone ? start + (timeOf(event.DTEND) - timeOf(event.DTSTART)) : timeOf({ ...event.DTSTART, wall: wall + lasts });
    if (start >= to || (end <= from && !(start === end && start >= from))) return;
    const uid = event.UID ?? '';
    found.push({
      id: `${uid}@${start}`,
      title: (event.SUMMARY ?? '').replace(/\s+/g, ' ').trim() || 'Busy',
      start, end, time: start,
      allDay: event.DTSTART.day,
      place: (event.LOCATION ?? '').replace(/\s+/g, ' ').trim(),
      join: meeting(event),
      url: page(event, uid, event['RECURRENCE-ID'] ? timeOf(event['RECURRENCE-ID']) : start, address),
      state: 'event',
    });
  };

  for (const event of plain) add(event, event.DTSTART.wall);
  for (const event of masters) {
    const without = new Set([...(moved.get(event.UID) ?? []), ...event.gone.map(timeOf)]);
    const gone = (wall) => without.has(timeOf({ ...event.DTSTART, wall }));
    const { wall, zone } = event.DTSTART;
    for (const extra of event.extra ?? []) if (!gone(extra.wall)) add(event, extra.wall);
    if (!event.RRULE) {
      if (!gone(wall)) add(event, wall);
      continue;
    }
    const rule = Object.fromEntries(event.RRULE.split(';').map((each) => each.split('=')));
    const last = rule.UNTIL ? stamp({ params: { TZID: zone }, value: rule.UNTIL }) : null;
    // A last day counts to its end.
    const ends = last ? timeOf(last.day ? { wall: last.wall + DAY - 1, zone, day: false } : last) : Infinity;
    const span = event.DTEND ? event.DTEND.wall - wall : 0;
    const clockTime = wall % DAY;
    let left = Number(rule.COUNT) || Infinity;
    for (const day of days(rule, wall, from - span - 2 * DAY)) {
      if (day === null) continue;
      if (left-- <= 0 || day > to + 2 * DAY) break;
      if (timeOf({ ...event.DTSTART, wall: day + clockTime }) > ends) break;
      if (!gone(day + clockTime)) add(event, day + clockTime);
    }
  }
  return found;
}
