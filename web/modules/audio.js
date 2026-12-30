// A column holding the address of an audio stream, as a play button.
//   { "module": "audio", "column": "url_stream" }
//
// Nothing is fetched until the button is pressed. One stream plays at a
// time, and it goes on playing while the results change: a bar at the foot
// of the page says what is playing and stops it.

import { el, httpUrl } from './dom.js';

let playing = null; // { url, audio }
let bar = null;

function mark() {
  for (const button of document.querySelectorAll('button[data-stream]')) {
    const on = playing?.url === button.dataset.stream;
    button.textContent = on ? '■ Stop' : '▶ Play';
    button.setAttribute('aria-pressed', on);
  }
}

function stop() {
  if (playing) {
    playing.audio.pause();
    playing.audio.removeAttribute('src');
    playing.audio.load();
  }
  playing = null;
  if (bar) bar.hidden = true;
  mark();
}

function play(url, label) {
  stop();
  if (!bar) {
    bar = el('div', { id: 'player' }, el('button', { type: 'button' }, '■ Stop'), el('span'), el('span', { class: 'quiet' }));
    bar.firstChild.onclick = stop;
    document.body.append(bar);
  }
  const [, name, state] = bar.children;
  const audio = new Audio();
  const mine = playing = { url, audio };
  const say = text => { if (playing === mine) state.textContent = text; };
  bar.firstChild.textContent = '■ Stop';
  name.textContent = label;
  state.textContent = 'connecting…';
  bar.hidden = false;
  audio.onplaying = () => say('playing');
  audio.onwaiting = () => say('buffering…');
  audio.onended = () => { if (playing === mine) stop(); };
  const failed = () => {
    if (playing !== mine) return;
    stop();
    name.textContent = label;
    state.textContent = 'would not play in this browser';
    bar.firstChild.textContent = 'Close';
    bar.hidden = false;
  };
  audio.onerror = failed;
  audio.src = url;
  audio.play().catch(failed);
  mark();
}

export default function audio(item, settings, page) {
  const url = httpUrl(item[settings.column]);
  if (!url) return null;
  const on = playing?.url === url.href;
  const button = el('button', { type: 'button', 'data-stream': url.href, 'aria-pressed': on }, on ? '■ Stop' : '▶ Play');
  button.onclick = () => (playing?.url === url.href ? stop() : play(url.href, page.label(item)));
  return el('div', { class: 'audio' }, button, el('span', { class: 'quiet' }, url.host));
}
