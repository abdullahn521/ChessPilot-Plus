import chess,chess.engine,json,time,statistics,sys
from collections import defaultdict
p=sys.argv[1]
openings=['e2e4 e7e5 g1f3 b8c6','d2d4 d7d5 c2c4 e7e6','c2c4 e7e5 b1c3 g8f6','e2e4 c7c5 g1f3 d7d6','d2d4 g8f6 c2c4 g7g6','g1f3 d7d5 g2g3 g8f6']
L=lambda ms:chess.engine.Limit(time=ms/1000)
rows=[]
with chess.engine.SimpleEngine.popen_uci(p) as e:
 e.configure({'Threads':1,'Hash':64})
 for opening in openings:
  original=chess.Board()
  for m in opening.split():original.push_uci(m)
  # Rank replies from the exact same continuation position across methods.
  fresh=object()
  pick=e.play(original,L(60),game=fresh)
  opponent=original.copy();opponent.push(pick.move)
  facts=e.analyse(opponent,L(55),multipv=4,game=fresh)
  predicted=list(dict.fromkeys([pick.ponder]+[a['pv'][0] for a in facts]))
  predicted=[m for m in predicted if m is not None and m in opponent.legal_moves][:4]
  if len(predicted)<4:continue
  for i,reply in enumerate(predicted):
   board=opponent.copy();board.push(reply)
   reference_game=object()
   # Deep single-PV engine answer is a proxy, not objective tactical truth.
   reference=e.play(board,L(300),game=reference_game).move
   g=object()
   e.configure({'Clear Hash':None})
   e.ping()
   t=time.perf_counter_ns();a=e.play(board,L(45),game=g).move
   rows.append(dict(mode='fresh_45ms',rank=i+1,latency_us=(time.perf_counter_ns()-t)/1000,agrees=a==reference))
   # Stockfish's native single-reply pondering. Use the ponder move it actually chooses,
   # which can differ after a fresh search even in the same root.
   g=object()
   ponder=e.play(original,L(60),game=g,ponder=True)
   if ponder.move==pick.move:
    time.sleep(.12)
    t=time.perf_counter_ns();a=e.play(board,L(45),game=g,ponder=False).move
    rows.append(dict(mode='native_ponder_hit' if ponder.ponder==reply else 'native_ponder_miss',rank=i+1,latency_us=(time.perf_counter_ns()-t)/1000,agrees=a==reference))
   # Shared 120ms budget; higher-ranked branches get more preparation.
   g=object();prep={}
   for candidate,ms in zip(predicted,(50,40,30)):
    candidate_board=opponent.copy();candidate_board.push(candidate)
    prep[candidate]=e.play(candidate_board,L(ms),game=g).move
   t=time.perf_counter_ns()
   if reply in prep:
    a=prep[reply];assert a in board.legal_moves
   else:
    a=e.play(board,L(45),game=g).move
   rows.append(dict(mode='three_branch_hit' if reply in prep else 'three_branch_miss',rank=i+1,latency_us=(time.perf_counter_ns()-t)/1000,agrees=a==reference))
modes=defaultdict(list)
for r in rows:modes[r['mode']].append(r)
print(json.dumps({'samples':rows,'summary':{m:{'samples':len(s),'matches_deeper_search':sum(r['agrees'] for r in s),'median_ms':round(statistics.median(r['latency_us'] for r in s)/1000,4)} for m,s in modes.items()}},indent=2))
