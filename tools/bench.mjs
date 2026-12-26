// claude -p 로 샘플 차트를 분석해 시간과 좌표 오차를 잰다. 앱과 같은 실행 옵션을 쓴다.
// node tools/bench.mjs --models claude-opus-5-6 --effort low --charts triangle,range,down --runs 2 --warm 1 --jobs 4
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

const root = path.resolve(import.meta.dirname, '..');
const arg = (k, d) => { const i = process.argv.indexOf('--' + k); return i < 0 ? d : process.argv[i + 1]; };
const list = (k, d) => arg(k, d).split(',');
const models = list('models', 'claude-opus-5-6'), efforts = list('effort', 'low'), charts = list('charts', 'triangle,range,down,long');
const warm = arg('warm', '1') === '1', runs = +arg('runs', '1');
const width = +arg('width', '1400'), k = width / 1400;
const env = { ...process.env };
for (const k of Object.keys(env)) if (/^(CLAUDE|ANTHROPIC_)/.test(k)) delete env[k];
const sys = fs.readFileSync(arg('prompt', root + '/resources/prompt.md'), 'utf8');

// 새 형식(한 글자 명령)과 옛 JSON 형식을 모두 읽는다. 좌표는 원래 크기로 되돌린다.
function parse(l) {
  if (l[0] === '{') return JSON.parse(l);
  const q = l.indexOf('"'), f = l.slice(0, q < 0 ? undefined : q).trim().split(/\s+/), u = (v) => Math.round(+v / k);
  const P = f.filter((x) => /^\d+,\d+$/.test(x)).map((x) => x.split(',').map(u));
  switch (f[0]) {
    case 'R': case 'S': return { t: 'level', kind: f[0] === 'S' ? 'support' : 'resistance', y: u(f[1]), touch: P };
    case 'T': return { t: 'trend', a: P[0], b: P.at(-1) };
    case 'P': return { t: 'pattern', pts: P };
    case 'H': case 'L': { const n = (v) => +v.replaceAll(',', ''); return { t: f[0], y: u(f[1]), price: n(f[2]), now: n(f[3]), why: l.slice(q + 1) }; }
    case 'C': case 'Z': case 'U': case 'D': return { t: f[0], y: u(f[1]), price: +f[2].replaceAll(',', ''), pts: f.slice(3).filter((x) => /^\d+,\d+$/.test(x)).map((x) => x.split(',').map(u)) };
    case 'M': case 'N': return { t: f[0], pts: P };
    case 'I': return { t: 'I', name: l.slice(q + 1) };
    case 'E': case 'F': return { t: f[0], y: u(f[1]), price: +f[2].replaceAll(',', ''), why: l.slice(q + 1) };
    default: throw new Error(l);
  }
}

function run(model, effort, chart) {
  return new Promise(async (done) => {
    const p = spawn('claude', ['-p', '--safe-mode', '--strict-mcp-config', '--tools', '', '--no-session-persistence',
      '--model', model, '--effort', effort, '--system-prompt', sys,
      '--input-format', 'stream-json', '--output-format', 'stream-json', '--include-partial-messages', '--verbose'],
      { env, cwd: root + '/test' });
    let err = ''; p.stderr.on('data', (d) => (err += d));
    if (warm) await new Promise((r) => setTimeout(r, 3000));
    const t0 = performance.now(), sec = () => +((performance.now() - t0) / 1000).toFixed(2);
    let buf = '', text = '', first, res, api; const lines = [];
    const line = (l) => { l = l.trim(); if (!l) return; try { lines.push({ ...parse(l), sec: sec() }); } catch { lines.push({ sec: sec(), bad: l }); } first ??= sec(); };
    p.stdout.on('data', (d) => {
      buf += d; let i;
      while ((i = buf.indexOf('\n')) >= 0) {
        const s = buf.slice(0, i); buf = buf.slice(i + 1); if (!s) continue;
        const m = JSON.parse(s);
        if (m.type === 'stream_event') api ??= sec();
        if (m.type === 'stream_event' && m.event.delta?.type === 'text_delta') {
          text += m.event.delta.text; let j;
          while ((j = text.indexOf('\n')) >= 0) { line(text.slice(0, j)); text = text.slice(j + 1); }
        }
        if (m.type === 'result') { line(text); res = m; p.stdin.end(); }
      }
    });
    p.on('close', () => done({ api, first, lines, res, err }));
    const data = fs.readFileSync(width === 1400 ? `${root}/test/${chart}.png` : `${arg('dir')}/${chart}.png`).toString('base64');
    p.stdin.write(JSON.stringify({ type: 'user', message: { role: 'user', content: [
      { type: 'image', source: { type: 'base64', media_type: 'image/png', data } },
      { type: 'text', text: `이미지 크기 ${width}x${Math.round(840 * k)}. 지금 화면을 분석해 그려라.` }] } }) + '\n');
  });
}

const jobs = [], sum = {};
for (let n = 0; n < runs; n++) for (const c of charts) for (const m of models) for (const e of efforts) jobs.push([c, m, e]);
async function worker() {
  for (let j; (j = jobs.shift());) {
    const [chart, model, effort] = j, T = JSON.parse(fs.readFileSync(`${root}/test/${chart}.json`)), out = [];
    const r = await run(model, effort, chart), total = r.lines.at(-1)?.sec;
    // 그림이 차트를 얼마나 덮는지: 가로를 10칸으로 나눠 도형이 걸친 칸 수 (시나리오와 영역 표시는 뺀다)
    const cells = new Set(), [x0, x1] = [16, T.last[0]];
    const cover = (a, b) => { for (let i = 0; i < 10; i++) { const l = x0 + (x1 - x0) * i / 10, r = x0 + (x1 - x0) * (i + 1) / 10; if (a < r && b >= l) cells.add(i); } };
    for (const l of r.lines) { const xs = [...(l.touch || []), ...(l.pts || []), ...(l.a ? [l.a, l.b] : [])].map((p) => p[0]); if (!xs.length || ['C', 'U', 'D', 'H', 'L', 'chart', 'path'].includes(l.t)) continue; cover(Math.min(...xs), Math.max(...xs)); }
    const kinds = r.lines.map((l) => l.t === 'level' ? (l.kind === 'support' ? 'S' : 'R') : l.t[0].toUpperCase()).join('');
    const brk = Object.fromEntries(r.lines.filter((l) => l.t === 'U' || l.t === 'D').map((l) => [l.t, l.pts.at(-1)[1]]));
    for (const l of r.lines) if (l.t === 'H' || l.t === 'L') { const [a, z] = T.axis, y = a[0] + (z[0] - a[0]) * l.price / z[1]; out.push(`${l.t}=${l.price}(${l.why}) y오차=${Math.round(l.y - y)} 지금값${l.now === T.now ? '맞음' : `틀림(${l.now}/${T.now})`} 경로끝차=${brk[l.t === 'H' ? 'U' : 'D'] - l.y} ${l.sec}s`); }
    for (const l of r.lines) if (l.t === 'U' || l.t === 'D') { const [a, z] = T.axis; out.push(`${l.t === 'U' ? '매수' : '매도'}=${l.price} y오차=${Math.round(l.y - a[0] - (z[0] - a[0]) * l.price / z[1])} ${l.sec}s${(l.t === 'U') === (l.price > T.now) ? '' : ' 방향틀림'}`); }
    // 손절선 위치와 손익비
    const get = (t) => r.lines.find((l) => l.t === t);
    for (const [e, u, h] of [['E', 'U', 'H'], ['F', 'D', 'L']]) { const [x, y, z] = [get(e), get(u), get(h)]; if (!x || !y || !z) { out.push(`${e}=없음`); continue; } const [a, b] = T.axis; out.push(`손절${e}=${x.price}(${x.why}) y오차=${Math.round(x.y - a[0] - (b[0] - a[0]) * x.price / b[1])} 손익비=${((z.price - y.price) / (y.price - x.price)).toFixed(2)}`); }
    out.push(`이름=${get('I')?.name ?? '없음'}`);
    const near = (p) => Math.round(Math.min(...T.pivots.map((q) => Math.hypot(q[0] - p[0], q[1] - p[1]))));
    for (const l of r.lines) {
      if (l.t === 'level') { const y = l.kind === 'support' ? T.supportY : T.resistanceY; out.push(`${l.kind}Δy=${y == null ? '?' : l.y - y}`); }
      const ps = l.touch || (l.t === 'trend' ? [l.a, l.b] : l.t === 'pattern' ? l.pts : null);
      if (ps) out.push(`${l.t}점=${ps.map(near)}`);
    }
    (sum[`${model} ${effort}`] ??= []).push([r.first, total]);
    console.log(`${chart} ${model} ${effort} 응답시작=${r.api}s 첫=${r.first}s 전체=${total}s 줄=${r.lines.length} 출력토큰=${r.res?.usage?.output_tokens} 덮은칸=${[...cells].sort().join('')} (${cells.size}/10) ${kinds} 오류줄=${r.lines.filter((l) => l.bad).length} $${r.res?.total_cost_usd?.toFixed(4)} ${out.join(' ')}`);
    if (arg('show') || !r.lines.length) console.log(r.lines.map((l) => JSON.stringify(l)).join('\n'), r.err.slice(0, 500), r.res?.is_error ? r.res.result : '');
  }
}
await Promise.all(Array.from({ length: +arg('jobs', '4') }, worker));
const med = (a) => a.sort((x, y) => x - y)[a.length >> 1];
for (const [k, v] of Object.entries(sum)) console.log(`== ${k} n=${v.length} 첫 도형 중앙값 ${med(v.map((x) => x[0]))}s, 전체 중앙값 ${med(v.map((x) => x[1]))}s, 최대 ${Math.max(...v.map((x) => x[1]))}s`);
