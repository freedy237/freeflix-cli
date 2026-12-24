const API = "https://v3-cinemeta.strem.io";
const view = document.getElementById("view");
const input = document.getElementById("query");
let currentRoute = 0; // Lets a slow answer be dropped once the visitor has moved on.

// Text goes in as text nodes, so nothing from the API is parsed as HTML.
function el(tag, props = {}, ...children) {
  const node = Object.assign(document.createElement(tag), props);
  node.append(...children.filter((child) => child != null && child !== false));
  return node;
}

async function api(path) {
  const response = await fetch(`${API}/${path}.json`);
  if (response.status === 404) return {};
  if (!response.ok) throw new Error(`Cinemeta answered ${response.status}`);
  return { ...await response.json(), redirected: response.redirected };
}

const findImdbId = (text) => text.match(/\btt\d{7,}\b/)?.[0];
const ICONS = {
  play: '<path d="M7 4v16l13-8z"/>',
  prev: '<path d="m15 5-7 7 7 7"/>',
  next: '<path d="m9 5 7 7-7 7"/>',
};
function icon(name) {
  const box = el("template", { innerHTML: `<svg viewBox="0 0 24 24" aria-hidden="true">${ICONS[name]}</svg>` });
  return box.content.firstChild;
}
const titleLink = (title) => `#/title/${title.id}/${title.type}`;
const message = (text) => el("p", { className: "message" }, text);
const typeName = (type) => (type === "series" ? "TV series" : "Movie");

function poster(title) {
  const box = el("div", { className: "poster" }, title.name);
  if (title.poster) {
    const img = el("img", { src: title.poster, alt: "", loading: "lazy" });
    img.onerror = () => img.remove();
    box.append(img);
  }
  return box;
}

function cards(titles) {
  return titles.map((title) =>
    el("li", {}, el("a", { className: "card", href: titleLink(title) },
      (() => {
        const box = poster(title);
        if (title.imdbRating) {
          box.append(el("span", { className: "rating" }, el("span", { className: "star" }, "★ "), title.imdbRating));
        }
        box.append(el("span", { className: "go" }, el("span", {}, icon("play"))));
        return box;
      })(),
      el("strong", {}, title.name),
      el("small", {}, [title.releaseInfo, typeName(title.type)].filter(Boolean).join(" · ")))));
}

const grid = (titles) => el("ul", { className: "grid" }, ...cards(titles));

function rail(name, titles, more) {
  if (!titles.length) return null;
  const track = el("ul", { className: "track" }, ...cards(titles));
  const arrow = (direction, label, step) => {
    const button = el("button", { className: `arrow ${direction} glass`, type: "button" }, icon(direction));
    button.setAttribute("aria-label", `Scroll ${name} ${label}`);
    button.onclick = () => track.scrollBy({ left: step * track.clientWidth * 0.75, behavior: "smooth" });
    return button;
  };
  const prev = arrow("prev", "left", -1), next = arrow("next", "right", 1);
  prev.hidden = true;
  track.onscroll = () => {
    prev.hidden = track.scrollLeft < 10;
    next.hidden = track.scrollLeft > track.scrollWidth - track.clientWidth - 10;
  };
  return el("section", {},
    el("div", { className: "head" }, el("h2", {}, name), more && el("a", { href: more }, "See all")),
    el("div", { className: "rail" }, prev, track, next));
}

function backdrop(title) {
  const box = el("div", { className: "backdrop" });
  if (title.background) {
    const img = el("img", { src: title.background, alt: "" });
    img.onerror = () => img.remove();
    box.append(img);
  }
  return box;
}

function factLine(title) {
  return [title.releaseInfo, typeName(title.type), title.runtime, title.genres?.slice(0, 3).join(", ")]
    .filter(Boolean).join(" · ");
}

function lead(title, label, ...actions) {
  const heading = el("h1", {}, title.name);
  if (title.logo) {
    // The name stays until the logo has loaded, and for good if there is none.
    const logo = el("img", { src: title.logo, alt: title.name });
    logo.onload = () => heading.replaceChildren(logo);
  }
  return el("div", { className: "lead" },
    el("div", { className: "eyebrow" },
      el("span", { className: "chip" }, label),
      title.imdbRating && el("span", { className: "star" }, `★ ${title.imdbRating}`)),
    heading,
    el("p", { className: "facts" }, factLine(title)),
    title.description && el("p", { className: "blurb" }, title.description),
    el("div", { className: "actions" }, ...actions));
}

function hero(titles) {
  const slides = titles.map(backdrop);
  const content = el("div");
  const dots = titles.map((title, i) => {
    const dot = el("button", { type: "button" }, el("i"));
    dot.setAttribute("aria-label", `Show ${title.name}`);
    dot.onclick = () => show(i);
    // The filling bar is the timer, so pausing it in CSS pauses the carousel too.
    dot.addEventListener("animationend", () => show((i + 1) % titles.length));
    return dot;
  });
  function show(index) {
    slides.forEach((slide, i) => slide.classList.toggle("on", i === index));
    dots.forEach((dot, i) => dot.classList.toggle("on", i === index));
    const title = titles[index];
    content.replaceChildren(lead(title, `Popular ${title.type === "series" ? "series" : "movie"}`,
      el("a", { className: "btn primary", href: titleLink(title) }, icon("play"), "Watch")));
  }
  show(0);
  return el("section", { className: "hero", ariaLabel: "Featured titles" }, ...slides,
    el("div", { className: "shade" }),
    el("div", { className: "wrap" }, content, el("div", { className: "dots" }, ...dots)));
}

const catalog = async (type, genre) =>
  (await api(`catalog/${type}/top${genre ? `/genre=${genre}` : ""}`)).metas ?? [];

async function homePage() {
  // One rail that fails should not take the whole page down, unless nothing loaded at all.
  const answers = await Promise.allSettled([
    catalog("movie"), catalog("series"), catalog("movie", "Action"),
    catalog("movie", "Comedy"), catalog("movie", "Horror"), catalog("series", "Drama"),
  ]);
  if (answers.every((answer) => answer.status === "rejected")) throw answers[0].reason;
  const [movies, series, action, comedy, horror, drama] = answers.map((answer) => (answer.value ?? []).slice(0, 24));
  const featured = [movies[0], series[0], movies[1], series[1], movies[2]].filter((title) => title?.background);
  return ["Matinee", featured.length ? hero(featured) : null,
    el("div", { className: "wrap stack" },
      rail("Popular movies", movies, "#/movies"),
      rail("Popular TV", series, "#/tv"),
      rail("Action movies", action),
      rail("Comedy movies", comedy),
      rail("Horror movies", horror),
      rail("TV dramas", drama))];
}

async function browsePage(type, name) {
  return [`${name} - Matinee`, page(name, grid(await catalog(type)))];
}

const page = (heading, ...content) =>
  el("div", { className: "wrap page" }, el("h1", {}, heading), ...content);

async function searchPage(query) {
  const path = (type) => `catalog/${type}/top/search=${encodeURIComponent(query)}`;
  const [movies, series] = await Promise.all([api(path("movie")), api(path("series"))]);
  const titles = [];
  const a = movies.metas ?? [], b = series.metas ?? [];
  for (let i = 0; i < Math.max(a.length, b.length); i++) {
    titles.push(...[a[i], b[i]].filter(Boolean));
  }
  return [`${query} - Matinee`, page(`Results for “${query}”`,
    titles.length ? grid(titles) : message("Nothing found. Check the spelling, or paste the IMDb link."))];
}

async function titlePage(id, type) {
  // An IMDb ID does not say whether it is a movie or a series, so without a type ask for both.
  // For the wrong type Cinemeta redirects to a fallback that can describe an unrelated title,
  // so an answer given without a redirect is the one to trust.
  const types = type === "movie" || type === "series" ? [type] : ["series", "movie"];
  const answers = await Promise.allSettled(types.map((t) => api(`meta/${t}/${id}`)));
  const found = answers.map((answer) => answer.value).filter((value) => value?.meta?.name);
  const title = (found.find((value) => !value.redirected) ?? found[0])?.meta;
  if (!title) {
    const failed = answers.find((answer) => answer.status === "rejected");
    if (failed) throw failed.reason;
    return ["Not found - Matinee", page("Title not found",
      message(`There is no movie or series for ${id}. Check the link, or search by name.`))];
  }

  const list = el("dl");
  for (const [label, value] of [["Genre", title.genres], ["Director", title.director], ["Cast", title.cast]]) {
    if (value?.length) list.append(el("dt", {}, label), el("dd", {}, [].concat(value).join(", ")));
  }
  const imdb = () => el("a", { className: "btn chip", href: `https://www.imdb.com/title/${id}/`, target: "_blank", rel: "noopener" }, "View on IMDb");

  const image = backdrop(title);
  image.classList.add("on");
  const play = el("button", { className: "btn primary", type: "button" }, icon("play"), "Play");
  const top = el("section", { className: "hero" }, image, el("div", { className: "shade" }),
    el("div", { className: "wrap" }, lead(title, typeName(title.type), play, imdb())));
  const watching = el("div", { className: "wrap" });

  function watch(season, episode) {
    const about = el("div", { className: "about" }, el("h1", {}, title.name),
      season != null && el("p", { className: "now" }, `Season ${season}, episode ${episode}`),
      el("p", { className: "facts" }, factLine(title)),
      title.description && el("p", {}, title.description),
      el("div", { className: "actions" }, imdb()));
    watching.replaceChildren(player(title, season, episode), about);
    if (top.isConnected) top.replaceWith(watching);
    scrollTo(0, 0);
  }

  const episodes = title.type === "series" ? episodePicker(title, watch) : null;
  play.onclick = () => (episodes ? episodes.playFirst() : watch());
  return [`${title.name} - Matinee`, top, el("div", { className: "wrap" }, episodes?.node, list)];
}

function episodePicker(title, watch) {
  const all = (title.videos ?? []).filter((video) => video.season != null && video.number != null);
  // A series with no episode list can still be played from its start.
  if (!all.length) all.push({ season: 1, number: 1, name: "Episode 1" });
  // Season 0 holds the specials, which belong after the real seasons.
  const seasons = [...new Set(all.map((video) => video.season))].sort((a, b) => (a || Infinity) - (b || Infinity));
  const inSeason = (season) => all.filter((video) => video.season === season).sort((a, b) => a.number - b.number);
  let current;

  const select = el("select", {}, ...seasons.map((season) =>
    el("option", { value: season }, season === 0 ? "Specials" : `Season ${season}`)));
  select.setAttribute("aria-label", "Season");
  const items = el("ol", { className: "episodes" });

  function list() {
    items.replaceChildren(...inSeason(Number(select.value)).map((video) => {
      const button = el("button", { type: "button" },
        el("span", {}, String(video.number)), video.name || `Episode ${video.number}`);
      if (video === current) button.setAttribute("aria-current", "true");
      button.onclick = () => play(video);
      return el("li", {}, button);
    }));
  }
  function play(video) {
    current = video;
    list();
    watch(video.season, video.number);
  }
  select.onchange = list;
  list();
  return {
    node: el("section", {}, el("div", { className: "head" }, el("h2", {}, "Episodes"), select), items),
    playFirst: () => play(inSeason(Number(select.value))[0]),
  };
}

// YouTube refuses to show its normal pages in a frame; turn those links into embed links.
function toEmbeddable(link) {
  const url = new URL(link, location.href);
  const host = url.hostname.replace(/^(www|m|music)\./, "");
  let video;
  if (host === "youtu.be") video = url.pathname.slice(1);
  else if (host === "youtube.com") {
    video = url.searchParams.get("v") ?? url.pathname.match(/^\/(?:shorts|embed|live)\/([^/]+)/)?.[1];
  }
  return video ? `https://www.youtube-nocookie.com/embed/${video}?autoplay=1` : url.href;
}

function player(title, season, episode) {
  const link = getEmbedUrl(title, season, episode);
  return el("div", { className: "player" }, link
    ? el("iframe", {
        src: toEmbeddable(link),
        title: title.name,
        allow: "autoplay; encrypted-media; fullscreen; picture-in-picture",
        referrerPolicy: "strict-origin-when-cross-origin",
      })
    : el("p", { className: "empty" }, "No video has been added yet."));
}

async function render() {
  const route = ++currentRoute;
  const [, name = "", raw = "", type] = location.hash.split("/");
  let content;
  for (const link of document.querySelectorAll("[data-page]")) {
    if (link.dataset.page === name) link.setAttribute("aria-current", "page");
    else link.removeAttribute("aria-current");
  }
  view.replaceChildren(el("div", { className: "wrap page" }, message("Loading…")));
  try {
    const value = decodeURIComponent(raw);
    input.value = name === "search" ? value : "";
    if (name === "title") content = await titlePage(value, type);
    else if (name === "movies") content = await browsePage("movie", "Movies");
    else if (name === "tv") content = await browsePage("series", "TV series");
    else if (name === "search" && value) content = await searchPage(value);
    else content = await homePage();
  } catch (error) {
    console.error(error);
    const retry = el("a", { className: "btn primary", href: location.hash || "#/" }, "Try again");
    retry.onclick = (event) => { event.preventDefault(); render(); };
    content = ["Matinee", page("The page could not be loaded", retry)];
  }
  if (route !== currentRoute) return;
  const [heading, ...nodes] = content;
  document.title = heading;
  view.replaceChildren(...nodes.filter(Boolean));
  scrollTo(0, 0);
}

document.getElementById("search").onsubmit = (event) => {
  event.preventDefault();
  const text = input.value.trim();
  if (!text) return;
  const id = findImdbId(text);
  const next = id ? `#/title/${id}` : `#/search/${encodeURIComponent(text)}`;
  if (location.hash === next) render();
  else location.hash = next;
};
const header = document.getElementById("top");
addEventListener("scroll", () => header.classList.toggle("scrolled", scrollY > 8), { passive: true });
addEventListener("hashchange", render);
render();
