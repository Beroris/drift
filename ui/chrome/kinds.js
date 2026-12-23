// What a tab is about, worked out from its address alone: which group it goes in in the brain view.
// Nothing is looked up or sent anywhere. A site the list doesn't know goes by its name or by what
// its address starts with, and one with several tabs open is a group of its own.

/** The groups, in the order they're offered: what each is called and its colour, which is one of
 *  the workspaces' (shared/looks.js). */
export const KINDS = new Map([
  ['mail', { name: 'Mail and calendar', hue: 'blue' }],
  ['chat', { name: 'Chat', hue: 'violet' }],
  ['work', { name: 'Work and documents', hue: 'teal' }],
  ['code', { name: 'Code', hue: 'green' }],
  ['ai', { name: 'AI', hue: 'orange' }],
  ['design', { name: 'Design', hue: 'pink' }],
  ['watch', { name: 'Watch', hue: 'red' }],
  ['listen', { name: 'Listen', hue: 'green' }],
  ['games', { name: 'Games', hue: 'violet' }],
  ['social', { name: 'Social', hue: 'pink' }],
  ['read', { name: 'Read', hue: 'yellow' }],
  ['shop', { name: 'Shopping', hue: 'orange' }],
  ['travel', { name: 'Travel and maps', hue: 'teal' }],
  ['money', { name: 'Money', hue: 'green' }],
  ['search', { name: 'Searches', hue: 'blue' }],
  ['home', { name: 'Home network', hue: 'yellow' }],
  ['drift', { name: 'Drift', hue: 'blue' }],
  ['other', { name: 'Everything else', hue: '' }],
]);

// Each site by its name, which covers the names under it. A more exact one wins.
const SITES = {
  mail: 'mail.google.com calendar.google.com outlook.com outlook.live.com outlook.office.com outlook.office365.com proton.me mail.yahoo.com fastmail.com icloud.com/mail icloud.com/calendar hey.com zoho.com/mail tuta.com calendly.com cal.com',
  chat: 'discord.com slack.com web.whatsapp.com whatsapp.com messenger.com web.telegram.org telegram.org teams.microsoft.com teams.live.com messages.google.com chat.google.com meet.google.com zoom.us element.io signal.org',
  work: 'docs.google.com drive.google.com sheets.google.com slides.google.com keep.google.com notion.so notion.com notion.site office.com sharepoint.com onedrive.live.com dropbox.com linear.app trello.com asana.com monday.com clickup.com atlassian.net atlassian.com airtable.com evernote.com obsidian.md todoist.com coda.io box.com miro.com linkedin.com indeed.com',
  code: 'github.com gist.github.com gitlab.com bitbucket.org stackoverflow.com stackexchange.com superuser.com serverfault.com npmjs.com crates.io docs.rs rust-lang.org pypi.org python.org developer.mozilla.org nodejs.org vercel.com netlify.com cloudflare.com supabase.com firebase.google.com console.cloud.google.com aws.amazon.com azure.com portal.azure.com learn.microsoft.com codepen.io codesandbox.io stackblitz.com replit.com docker.com kubernetes.io react.dev vuejs.org svelte.dev tailwindcss.com w3schools.com caniuse.com digitalocean.com sentry.io leetcode.com tauri.app expo.dev',
  ai: 'claude.ai claude.com anthropic.com chatgpt.com openai.com gemini.google.com aistudio.google.com perplexity.ai copilot.microsoft.com grok.com x.ai mistral.ai deepseek.com huggingface.co poe.com midjourney.com suno.com elevenlabs.io cursor.com ollama.com notebooklm.google.com',
  design: 'figma.com dribbble.com behance.net canva.com penpot.app framer.com webflow.com fonts.google.com unsplash.com pexels.com awwwards.com mobbin.com godly.website coolors.co fontshare.com madegooddesigns.com printables.com thingiverse.com makerworld.com onshape.com tinkercad.com',
  watch: 'youtube.com youtu.be netflix.com twitch.tv primevideo.com disneyplus.com hulu.com max.com hbomax.com vimeo.com crunchyroll.com tv.apple.com dailymotion.com kick.com plex.tv imdb.com letterboxd.com rottentomatoes.com paramountplus.com peacocktv.com trakt.tv bbc.co.uk/iplayer',
  listen: 'open.spotify.com spotify.com music.youtube.com soundcloud.com music.apple.com tidal.com deezer.com bandcamp.com last.fm genius.com podcasts.apple.com pocketcasts.com audible.com',
  games: 'store.steampowered.com steamcommunity.com steampowered.com epicgames.com itch.io gog.com roblox.com minecraft.net chess.com lichess.org nintendo.com playstation.com xbox.com ign.com nexusmods.com curseforge.com modrinth.com steamdb.info ea.com ubisoft.com battle.net riotgames.com op.gg',
  social: 'x.com twitter.com reddit.com instagram.com facebook.com tiktok.com threads.net threads.com bsky.app mastodon.social pinterest.com tumblr.com snapchat.com quora.com',
  read: 'news.ycombinator.com wikipedia.org medium.com substack.com nytimes.com theguardian.com bbc.com bbc.co.uk cnn.com reuters.com apnews.com washingtonpost.com wsj.com bloomberg.com theverge.com arstechnica.com wired.com techcrunch.com engadget.com goodreads.com archive.org dev.to news.google.com getpocket.com fandom.com arxiv.org economist.com ft.com aljazeera.com smh.com.au abc.net.au news.com.au 9to5mac.com tomshardware.com',
  shop: 'amazon.com amazon.co.uk amazon.de amazon.com.au amazon.ca ebay.com ebay.co.uk ebay.com.au etsy.com aliexpress.com walmart.com target.com bestbuy.com newegg.com ikea.com temu.com shein.com asos.com nike.com adidas.com shop.app gumtree.com gumtree.com.au craigslist.org pcpartpicker.com wayfair.com costco.com homedepot.com apple.com/shop bunnings.com.au kogan.com jbhifi.com.au',
  travel: 'maps.google.com google.com/maps google.com/travel google.com/flights airbnb.com booking.com expedia.com tripadvisor.com skyscanner.net skyscanner.com kayak.com uber.com lyft.com openstreetmap.org maps.apple.com hotels.com agoda.com waze.com flightradar24.com',
  money: 'paypal.com stripe.com wise.com revolut.com coinbase.com binance.com tradingview.com finance.yahoo.com robinhood.com chase.com bankofamerica.com wellsfargo.com americanexpress.com kraken.com ynab.com xero.com',
  search: 'google.com/search bing.com/search duckduckgo.com search.brave.com kagi.com/search ecosia.org startpage.com search.yahoo.com',
};

const KNOWN = new Map(Object.entries(SITES).flatMap(([kind, sites]) => sites.split(' ').map((site) => [site, kind])));

/** What the first part of an address says when nobody knows the rest. */
const STARTS = [
  [/^(web)?mail\d*$|^calendar$/, 'mail'],
  [/^(docs?|developers?|api|git|gitlab|dev|status|registry)$/, 'code'],
  [/^(shop|store|cart)$/, 'shop'],
  [/^(news|blog|wiki|read|magazine)$/, 'read'],
  [/^(chat|meet|messages?)$/, 'chat'],
  [/^(music|radio|podcasts?)$/, 'listen'],
  [/^(tv|watch|video|videos|movies?)$/, 'watch'],
  [/^(maps?|travel)$/, 'travel'],
  [/^(bank|banking)$/, 'money'],
];

/** Shops, banks and the like have a site to a country: `amazon.pl` is known by `amazon`. */
const EVERYWHERE = { amazon: 'shop', ebay: 'shop', ikea: 'shop', airbnb: 'travel', booking: 'travel', google: '', indeed: 'work' };

const PRIVATE = /^(10\.|127\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.|100\.(6[4-9]|[7-9]\d|1[01]\d|12[0-7])\.)|^\[(::1|f[cd])/i;

/** What the page at this address is about, as one of KINDS. 'other' if there's no telling. */
export function kindOf(url) {
  let at;
  try {
    at = new URL(url);
  } catch {
    return 'other';
  }
  if (at.protocol === 'drift:' || /^(chrome|webkit)-extension:$/.test(at.protocol)) return 'drift';
  if (!/^https?:$/.test(at.protocol)) return 'other';
  const host = at.hostname.replace(/^www\./, '').replace(/\.$/, '');
  if (host === 'localhost' || host.endsWith('.localhost') || /^127\.|^\[::1\]/.test(host)) return 'code';
  if (PRIVATE.test(host) || /\.(local|lan|internal|home|home\.arpa|ts\.net)$/.test(host) || /\.home\./.test(host) || !host.includes('.')) return 'home';

  // The longest name it's known by, and with the start of its path before without.
  const first = at.pathname.split('/')[1] ?? '';
  const parts = host.split('.');
  for (let from = 0; from < parts.length - 1; from++) {
    const name = parts.slice(from).join('.');
    const kind = KNOWN.get(`${name}/${first}`) ?? KNOWN.get(name);
    if (kind) return kind;
  }
  if (/^google\.[a-z.]+$/.test(host) && first) return KNOWN.get(`google.com/${first}`) ?? 'other';
  const about = parts.length > 2 && STARTS.find(([start]) => start.test(parts[0]));
  if (about) return about[1];
  return EVERYWHERE[parts[0]] || 'other';
}
