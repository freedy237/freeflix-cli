/*
 * Put your site here. These are the links that play when someone presses Play:
 *
 *   Movie:  https://mysite.com/embed/movie/27205?theme=dark
 *   Series: https://mysite.com/embed/tv/1399/1/1?theme=dark   (season 1, episode 1)
 */
const EMBED_SITE = "https://mysite.com/embed";

/*
 * `title.moviedb_id` is the TMDB number (27205); `title.id` is the IMDb one (tt1375666).
 * `season` and `episode` are the ones picked on the page, and are only set for a series.
 * Return "" to show "No video has been added yet."
 */
function getEmbedUrl(title, season, episode) {
  const id = title.moviedb_id;
  if (!id) return "";
  if (title.type === "series") {
    return `${EMBED_SITE}/tv/${id}/${season}/${episode}?theme=dark`;
  }
  return `${EMBED_SITE}/movie/${id}?theme=dark`;
}
