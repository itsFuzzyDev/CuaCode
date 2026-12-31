// The PNGs beside this are made from Lobe Icons (MIT) and Lucide (ISC). See README.md.
const { Resvg } = require('@resvg/resvg-js'), fs = require('fs')
const [, , lobe, lucide, out] = process.argv
const body = f => { const s = fs.readFileSync(f, 'utf8').replace(/<!--.*?-->/gs, ''); return [s.match(/viewBox="([^"]+)"/)[1], s.replace(/^[^]*?<svg[^>]*>/, '').replace(/<\/svg>\s*$/, '').replace(/<title>.*?<\/title>/, '')] }
const save = (name, size, svg) => fs.writeFileSync(`${out}/${name}.png`, new Resvg(svg, { fitTo: { mode: 'width', value: size } }).render().asPng())
// Two cells by one row is about square. The mark keeps to the left of it, and what is
// left on the right is the space before the text.
const mark = (name, file, colour, attrs = 'fill="currentColor" fill-rule="evenodd"', defs = '') => {
  const [box, inner] = body(file)
  save(name, 64, `<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 64 64" color="${colour}"><svg x="1" y="6" width="52" height="52" viewBox="${box}" ${attrs}>${defs}${inner}</svg></svg>`)
}
const logos = { anthropic: 'claude-color', openai: 'openai', gemini: 'gemini-color', deepseek: 'deepseek-color', ollama: 'ollama', openrouter: 'openrouter', nvidia: 'nvidia-color', together: 'together-color', mistral: 'mistral-color', groq: 'groq', xai: 'grok' }
for (const [name, file] of Object.entries(logos)) mark(name, `${lobe}/${file}.svg`, '#f4f4f4')
const stroke = 'fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"'
mark('file', `${lucide}/file.svg`, '#929292', stroke)
mark('copy', `${lucide}/copy.svg`, '#929292', stroke)
mark('copy-on', `${lucide}/copy.svg`, '#ffffff', stroke)
mark('copied', `${lucide}/check.svg`, '#7fd88f', stroke)
// What a model can do, in the colours the chat has for the same work.
mark('brain', `${lucide}/brain.svg`, '#b9a3f7', stroke)
mark('wrench', `${lucide}/wrench.svg`, '#f0a06c', stroke)
mark('eye', `${lucide}/eye.svg`, '#6fcfcb', stroke)
// Another agent, in the colour the chat has for its work.
mark('robot', `${lucide}/bot.svg`, '#f29ac9', stroke)
// Subagents: one that sends out three, in the colours their name has in a message.
const branch = '<linearGradient id="g" gradientUnits="userSpaceOnUse" x1="2" y1="12" x2="22" y2="12"><stop stop-color="#2fe0c0"/><stop offset=".55" stop-color="#a6e85c"/><stop offset="1" stop-color="#ffd84d"/></linearGradient>'
const agents = '<g stroke="url(#g)" stroke-width="2.4" stroke-linecap="round" fill="none"><path d="M6 12C12 12 11 4.5 17 4.5M6 12.01L17 12M6 12C12 12 11 19.5 17 19.5"/></g><g fill="url(#g)"><circle cx="5" cy="12" r="4"/><circle cx="19.5" cy="4.5" r="3"/><circle cx="19.5" cy="12" r="3"/><circle cx="19.5" cy="19.5" r="3"/></g>'
save('agents', 64, `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><svg x="1" y="6" width="52" height="52" viewBox="0 0 24 24">${branch}${agents}</svg></svg>`)
// Computer use: the agent's own cursor, in the colours it can have on the screen.
const colours = '<linearGradient id="g" gradientUnits="userSpaceOnUse" x1="4" y1="4" x2="19" y2="19"><stop stop-color="#3b9cff"/><stop offset=".45" stop-color="#b380ff"/><stop offset=".75" stop-color="#ff80bf"/><stop offset="1" stop-color="#ffab42"/></linearGradient>'
mark('pointer', `${lucide}/mouse-pointer-2.svg`, '#ffffff', stroke.replace('fill="none"', 'fill="url(#g)"').replace('currentColor', 'url(#g)'), colours)
const button = (name, ground, inner) => save(name, 128, `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><circle cx="32" cy="32" r="29" fill="${ground}"/>${inner}</svg>`)
const arrow = c => `<g transform="translate(14 14) scale(1.5)" fill="none" stroke="${c}" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round">${body(`${lucide}/arrow-up.svg`)[1]}</g>`
button('send-off', '#333333', arrow('#929292'))
button('send', '#ffffff', arrow('#1c1c1c'))
button('stop', '#333333', '<rect x="23" y="23" width="18" height="18" rx="3" fill="#ffffff"/>')
