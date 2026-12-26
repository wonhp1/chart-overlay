// API 방식 점검용 모의 서버. 실제 API 는 부르지 않는다.  node tools/mock-api.mjs 8099 [error|refusal]
import http from 'node:http';
const mode = process.argv[3];
http.createServer((q, r) => { let b = ''; q.on('data', (d) => (b += d)); q.on('end', () => {
  const j = JSON.parse(b), img = j.messages[0].content[0];
  console.log(JSON.stringify({ url: q.url, ver: q.headers['anthropic-version'], beta: q.headers['anthropic-beta'], key: !!q.headers['x-api-key'], model: j.model, effort: j.output_config, img: img.source.media_type, bytes: img.source.data.length }));
  if (mode === 'error') { r.writeHead(401, { 'content-type': 'application/json' }); return r.end('{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}'); }
  r.writeHead(200, { 'content-type': 'text/event-stream' });
  const ev = (o) => r.write(`event: ${o.type}\ndata: ${JSON.stringify(o)}\n\n`);
  const text = 'C up 16,100 1314,580 "1분 고점 막힘\nR 118 440 1310 447,118 "저항 72,400';
  ev({ type: 'message_start', message: {} });
  if (mode !== 'refusal') for (let i = 0; i < text.length; i += 17) ev({ type: 'content_block_delta', index: 0, delta: { type: 'text_delta', text: text.slice(i, i + 17) } });
  ev({ type: 'message_delta', delta: { stop_reason: mode === 'refusal' ? 'refusal' : 'end_turn' } }); ev({ type: 'message_stop' }); r.end();
}); }).listen(+process.argv[2] || 8099, '127.0.0.1');
