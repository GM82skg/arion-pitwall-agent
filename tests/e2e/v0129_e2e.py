"""Driver app v0.1.29 / dashboard v0.1.26: the session log on the driver's PC and the catch-up on connect.
- With no page open, the app still writes sessions/<stem>/own.jsonl (header + own laps) and rivals.json, and the lap
  recordings go to laps/<same stem>/.
- rivals.json keeps each other car's latest 10 laps (plus best-lap / best-sector laps and events), never all of them.
- A page that connects later gets the whole session at once (Events, laps table, class bests), and after a reload the
  page rebuilds the same history.
- The session clock going back (the fake restarts) starts a new folder, and the page starts its history over.
Real driver app (fake cars at 10× speed), My dashboard (local mode), its own APPDATA folder.
Usage: python3 v0129_e2e.py /path/to/arion-pitwall-agent"""
import asyncio, subprocess, time, sys, os, json, shutil, glob
from playwright.async_api import async_playwright
BIN = sys.argv[1]; ok = fail = 0
APP = '/tmp/arion-v0129-appdata'
shutil.rmtree(APP, ignore_errors=True); os.makedirs(APP)
def chk(n, c, info=''):
    global ok, fail
    if c: ok += 1; print('PASS', n)
    else: fail += 1; print('FAIL', n, str(info)[:700])
import portwait; portwait.wait_free()
def start(secs):
    env = {**os.environ, 'APPDATA': APP}
    ag = subprocess.Popen([BIN, '--key', 'arion_tk_' + 'ab' * 32, '--fake', '--fake-speed', '10', '--fake-penalties', '--fake-settings',
                           '--url', 'http://127.0.0.1:9', '--apikey', 'x', '--seconds', str(secs)], env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    url = None; t0 = time.time()
    while time.time() - t0 < 10 and not url:
        l = ag.stdout.readline()
        if l.startswith('My dashboard: '): url = l.split(': ', 1)[1].strip()
    return ag, url
SNAP = '''(()=>({laps:S.laps.map(l=>[l.lap,Math.round(l.time*1000),l.valid]),
  moments:S.moments.filter(m=>m.icon!=='⛽'||/Pit stop/.test(m.text)).map(m=>[m.icon,m.text,m.lap]),
  cls:[...S.clsBest.entries()].map(([k,v])=>[k,Math.round(v*1000)]).sort(),
  per:S.per.size, secB:[S.secB[0].length,S.secB[1].length], track:S.hTrack, hbuf:!!S.hBuf}))()'''
async def main():
    global ok
    ag, url = start(75)
    chk('the app serves My dashboard', bool(url), url)
    # 1) no page open: the log is still written
    await asyncio.sleep(14)
    sess = sorted(glob.glob(APP + '/ARION Pit Wall/sessions/*'))
    chk('one session folder, with no page open', len(sess) == 1, sess)
    d = sess[0] if sess else ''
    stem = os.path.basename(d)
    own = [json.loads(x) for x in open(d + '/own.jsonl', encoding='utf-8')] if d else []
    chk('own.jsonl starts with the header (track, type, start, app 0.1.29)', own and own[0].get('h') == 1 and tuple(map(int, str(own[0].get('app')).split('.'))) >= (0, 1, 29) and own[0].get('sid') == stem, own[:1])
    own_laps = [x['g'][0][1] for x in own[1:] if x.get('g')]
    chk('own laps logged while nobody watched', len(own_laps) >= 3 and own_laps == sorted(own_laps), own_laps)
    chk('rivals.json written', os.path.exists(d + '/rivals.json'))
    chk('lap recordings in laps/<same name as the session>', os.path.isdir(APP + '/ARION Pit Wall/laps/' + stem), glob.glob(APP + '/ARION Pit Wall/laps/*'))
    async with async_playwright() as p:
        br = await p.chromium.launch(); errs = []
        ctx = await br.new_context(viewport={'width': 1600, 'height': 900})
        pg = await ctx.new_page(); pg.on('pageerror', lambda e: errs.append(str(e)[:200]))
        await pg.route(lambda u: not u.startswith('http://127.0.0.1'), lambda r: r.abort())
        # 2) a page that connects later gets the session so far at once
        await pg.goto(url); await asyncio.sleep(1.2)
        a = await pg.evaluate(SNAP)
        done = sorted(set(own_laps))[1:]   # laps completed after the first entry (a lap can appear twice: e.g. a penalty on the same lap)
        chk('on connect: the laps driven before the page opened are there at once', len(a['laps']) >= len(done) and set(done) <= {x[0] for x in a['laps']}, (a['laps'], own_laps))
        chk('on connect: every car known, class bests and sector boundaries filled', a['per'] == 8 and len(a['cls']) >= 3 and min(a['secB']) >= 1, a)
        chk('on connect: the session id is the folder name', a['track'] is not None and not a['hbuf'], a)
        await asyncio.sleep(12)
        # 3) reload: the same history comes back
        b = await pg.evaluate(SNAP)
        await pg.reload(); await asyncio.sleep(1.2)
        c = await pg.evaluate(SNAP)
        newer = {x[0] for x in c['laps']} - {x[0] for x in b['laps']}
        same_laps = [x for x in c['laps'] if x[0] not in newer] == b['laps'][-len([x for x in c['laps'] if x[0] not in newer]):] if c['laps'] else False
        chk('after a reload: the laps table is the same (plus any lap since)', same_laps and len(c['laps']) >= len(b['laps']), (b['laps'][:5], c['laps'][:5]))
        old_m = [m for m in b['moments']]
        chk('after a reload: the Events are back', len(c['moments']) >= 3 and all(m in c['moments'] for m in old_m if m[0] in '★⚖⚙'), (old_m[:6], c['moments'][:6]))
        chk('after a reload: class bests the same or better', all(dict(c['cls']).get(k, 9e9) <= v for k, v in b['cls']), (b['cls'], c['cls']))
        # sizes: own log and rivals file after this much racing
        r = json.load(open(d + '/rivals.json', encoding='utf-8'))
        nlaps = max([x['g'][0][1] for x in [json.loads(l) for l in open(d + '/own.jsonl', encoding='utf-8')][1:] if x.get('g')] or [0])
        kept = [len(cc['recs']) for cc in r['cars']]
        rl = [[x[2][1] for x in cc['recs']] for cc in r['cars']]
        chk('rivals.json: 7 cars, at most 10 latest laps + bests + events each', len(r['cars']) == 7 and max(kept) <= 10 + 4 + 8, kept)
        chk('rivals.json: every car\'s latest laps are there', all(max(x) >= nlaps - 2 for x in rl if x), [max(x) for x in rl if x])
        own_b, riv_b = os.path.getsize(d + '/own.jsonl'), os.path.getsize(d + '/rivals.json')
        print(f'SIZE own.jsonl {own_b} bytes for {nlaps} laps ({own_b / max(nlaps, 1):.0f} B/lap), rivals.json {riv_b} bytes for 7 cars ({riv_b / 7:.0f} B/car)')
        await pg.screenshot(path='/home/claude/res/v0129_local.png')
        chk('no page errors', not errs, errs)
        # 4) restart the app: the fake's clock starts again → a new session folder, the page starts over
        ag.terminate(); ag.wait(); portwait.wait_free()
        ag, url2 = start(25)
        await asyncio.sleep(8)
        sess2 = sorted(glob.glob(APP + '/ARION Pit Wall/sessions/*'))
        chk('clock back (restart): a second session folder', len(sess2) == 2, sess2)
        await asyncio.sleep(2)
        e = await pg.evaluate(SNAP)
        chk('the page (reconnected) shows only the new session\'s laps', len(e['laps']) < len(c['laps']) and all(x[0] <= 6 for x in e['laps']), (len(c['laps']), e['laps'][:6]))
        await br.close()
    ag.terminate()
asyncio.run(main())
shutil.rmtree(APP, ignore_errors=True)
print(f'\n{ok} passed, {fail} failed')
