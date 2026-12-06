import 'dart:async';

import 'package:flutter/material.dart';
import 'package:chesspilot/pilot_controller.dart';

/// Isolated local chessboard. Native Rust owns the clock, legality and move trigger.
class BulletPracticeScreen extends StatefulWidget {
  const BulletPracticeScreen({required this.pilot, super.key});
  final PilotController pilot;

  @override
  State<BulletPracticeScreen> createState() => _BulletPracticeScreenState();
}

class _BulletPracticeScreenState extends State<BulletPracticeScreen>
    with WidgetsBindingObserver {
  static const _start = 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR';
  static const _pieces = {
    'k': '♚',
    'q': '♛',
    'r': '♜',
    'b': '♝',
    'n': '♞',
  };
  static const _clocks = [(60, 0), (60, 1), (120, 1)];

  Timer? _timer;
  Map<String, dynamic>? _game;
  bool _reading = false;
  bool _acting = false;
  bool _started = false;
  int? _gameId;
  bool _black = false;
  int _clock = 0;
  String? _selected;
  String? _error;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    if (state == AppLifecycleState.paused ||
        state == AppLifecycleState.detached) {
      if (_started) unawaited(_stop());
    }
  }

  Future<void> _startGame() async {
    _timer?.cancel();
    setState(() {
      _acting = true;
      _error = null;
      _game = null;
      _gameId = null;
      _selected = null;
    });
    final (base, increment) = _clocks[_clock];
    final response = await widget.pilot.read('practice_start', {
      'black': _black,
      'base': base,
      'increment': increment,
    });
    if (!mounted) return;
    setState(() {
      _acting = false;
      _gameId = response?['id'] as int?;
      _started = _gameId != null;
      if (!_started) _error = widget.pilot.error ?? 'Could not start practice.';
    });
    if (!_started) return;
    _timer = Timer.periodic(const Duration(milliseconds: 48), (_) => _read());
    await _read();
  }

  Future<void> _read() async {
    if (_reading || _acting || !_started) return;
    _reading = true;
    try {
      final response = await widget.pilot.read('practice_status');
      if (!mounted || !_started) return;
      final game = response?['practice'] as Map<String, dynamic>?;
      if (game == null || game['id'] != _gameId) return;
      final oldPly = (_game?['history'] as List?)?.length;
      final newPly = (game['history'] as List).length;
      if (oldPly != null && newPly < oldPly) return;
      setState(() {
        if (newPly != oldPly) _selected = null;
        _game = game;
      });
      if (game['result'] != null) {
        _timer?.cancel();
        setState(() => _started = false);
      }
    } finally {
      _reading = false;
    }
  }

  Future<void> _stop() async {
    _timer?.cancel();
    if (mounted) {
      setState(() {
        _started = false;
        _acting = true;
        _selected = null;
      });
    }
    await widget.pilot.read('practice_stop');
    final stopped = await widget.pilot.read('practice_status');
    if (!mounted) return;
    setState(() {
      _game = stopped?['practice'] as Map<String, dynamic>? ?? _game;
      _acting = false;
    });
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    _timer?.cancel();
    if (_started || _acting) unawaited(widget.pilot.read('practice_stop'));
    super.dispose();
  }

  List<String> get _legal =>
      (_game?['legal'] as List? ?? const []).cast<String>();
  List<String> get _history =>
      (_game?['history'] as List? ?? const []).cast<String>();

  Future<void> _press(String square) async {
    if (!_started || _acting) return;
    final choices = _legal
        .where((m) => m.startsWith('$_selected$square'))
        .toList();
    if (choices.isEmpty) {
      setState(
        () =>
            _selected = _legal.any((m) => m.startsWith(square)) ? square : null,
      );
      return;
    }
    var move = choices.first;
    if (choices.length > 1) {
      final promotion = await showDialog<String>(
        context: context,
        builder: (context) => SimpleDialog(
          title: const Text('Promote to'),
          children: [
            for (final target in ['q', 'r', 'b', 'n'])
              if (choices.any((choice) => choice.endsWith(target)))
                SimpleDialogOption(
                  onPressed: () => Navigator.pop(context, target),
                  child: Text(switch (target) {
                    'q' => 'Queen',
                    'r' => 'Rook',
                    'b' => 'Bishop',
                    _ => 'Knight',
                  }),
                ),
          ],
        ),
      );
      if (!mounted || !_started || promotion == null) return;
      move = choices.firstWhere((choice) => choice.endsWith(promotion));
    }
    final ply = _history.length;
    setState(() {
      _acting = true;
      _selected = null;
      _error = null;
    });
    final response = await widget.pilot.read('practice_play', {
      'id': _gameId,
      'ply': ply,
      'uci': move,
    });
    if (!mounted || !_started) return;
    setState(() {
      _acting = false;
      final game = response?['practice'] as Map<String, dynamic>?;
      if (game != null) {
        _game = game;
      } else {
        _error = widget.pilot.error ?? 'Move was not accepted.';
      }
    });
    await _read();
  }

  String _time(String side) {
    final initial = _clocks[_clock].$1 * 1000;
    final ms = _game?['${side}_ms'] as int? ?? initial;
    return '${ms ~/ 60000}:${(ms ~/ 1000 % 60).toString().padLeft(2, '0')}.${ms ~/ 100 % 10}';
  }

  Map<String, String> _board() {
    final rows = (_game?['placement'] as String? ?? _start).split('/');
    final squares = <String, String>{};
    for (var row = 0; row < 8; row++) {
      var file = 0;
      for (final piece in rows[row].split('')) {
        final empty = int.tryParse(piece);
        if (empty != null) {
          file += empty;
        } else {
          squares['${'abcdefgh'[file]}${8 - row}'] = piece;
          file++;
        }
      }
    }
    return squares;
  }

  @override
  Widget build(BuildContext context) {
    final board = _board();
    final reply = _game?['reply'] as Map?;
    final time = _clocks[_clock];
    final black = _game?['human'] == 'b' || (_game == null && _black);
    final last = _history.lastOrNull;
    final moves = _selected != null
        ? _legal
              .where((m) => m.startsWith(_selected!))
              .map((m) => m.substring(2, 4))
              .toSet()
        : const <String>{};
    return Scaffold(
      appBar: AppBar(title: const Text('Bullet Extreme')),
      body: SafeArea(
        child: Center(
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 530),
            child: ListView(
              padding: const EdgeInsets.all(14),
              children: [
                const Text(
                  'Local practice · Stockfish',
                  textAlign: TextAlign.center,
                ),
                const SizedBox(height: 8),
                Row(
                  mainAxisAlignment: MainAxisAlignment.spaceEvenly,
                  children: [
                    Text('White ${_time('white')}'),
                    Text('Black ${_time('black')}'),
                  ],
                ),
                const SizedBox(height: 10),
                AspectRatio(
                  aspectRatio: 1,
                  child: Column(
                    children: List.generate(
                      8,
                      (row) => Expanded(
                        child: Row(
                          children: List.generate(8, (col) {
                            final square =
                                '${'abcdefgh'[black ? 7 - col : col]}${black ? row + 1 : 8 - row}';
                            final piece = board[square];
                            final selected = _selected == square;
                            final highlighted =
                                last != null &&
                                (last.startsWith(square) ||
                                    last.substring(2, 4) == square);
                            final white =
                                piece != null && piece == piece.toUpperCase();
                            final color = (row + col).isEven
                                ? const Color(0xffded6ed)
                                : const Color(0xff796792);
                            return Expanded(
                              child: Semantics(
                                label: piece == null
                                    ? square
                                    : '${white ? 'White' : 'Black'} $square',
                                button: true,
                                selected: selected,
                                child: GestureDetector(
                                  key: ValueKey('bullet-square-$square'),
                                  behavior: HitTestBehavior.opaque,
                                  onTap: () => _press(square),
                                  child: ColoredBox(
                                    color: selected
                                        ? const Color(0xffcfbbff)
                                        : highlighted
                                        ? Color.lerp(
                                            color,
                                            const Color(0xffdfd56b),
                                            .55,
                                          )!
                                        : color,
                                    child: LayoutBuilder(
                                      builder: (context, constraints) => Center(
                                        child: piece?.toLowerCase() == 'p'
                                            ? CustomPaint(
                                                size: Size.square(constraints.maxHeight * .72),
                                                painter: _PawnMark(white: white),
                                              )
                                            : piece != null
                                            ? Text(
                                                _pieces[piece.toLowerCase()]!,
                                                style: TextStyle(
                                                  fontSize:
                                                      constraints.maxHeight *
                                                      .72,
                                                  color: white
                                                      ? const Color(0xfffaf4e8)
                                                      : const Color(0xff191322),
                                                  shadows: const [
                                                    Shadow(
                                                      color: Color(0xff2e263a),
                                                      blurRadius: 2,
                                                      offset: Offset(0, 1),
                                                    ),
                                                  ],
                                                  height: 1,
                                                ),
                                              )
                                            : moves.contains(square)
                                            ? const Icon(
                                                Icons.circle,
                                                size: 12,
                                                color: Color(0xff47365b),
                                              )
                                            : null,
                                      ),
                                    ),
                                  ),
                                ),
                              ),
                            );
                          }),
                        ),
                      ),
                    ),
                  ),
                ),
                const SizedBox(height: 12),
                Text(
                  _game?['result'] as String? ??
                      (_started
                          ? (_game?['turn'] == _game?['human']
                                ? 'Your move'
                                : 'Stockfish thinking')
                          : 'Choose your side and clock.'),
                  textAlign: TextAlign.center,
                ),
                if (reply != null)
                  ExpansionTile(
                    title: const Text('PlyNova Intelligence'),
                    subtitle: Text(
                      'Depth ${reply['depth']} · ${_milliseconds(reply['total_us'])} ms to native board',
                    ),
                    children: [
                      Text(
                        'Move seen → search: ${_milliseconds(reply['dispatch_us'])} ms',
                      ),
                      if (reply['lookup_us'] != null)
                        Text(
                          'Opening lookup: ${_milliseconds(reply['lookup_us'])} ms',
                        )
                      else
                        Text(
                          'Stockfish search: ${_milliseconds(reply['search_us'])} ms',
                        ),
                      Text('Source: ${reply['source']} · Ponder: off'),
                      if (reply['score'] case {
                        'kind': final kind,
                        'value': final value,
                      })
                        Text(
                          kind == 'mate'
                              ? 'Mate in $value'
                              : 'Evaluation: $value cp',
                        ),
                      Text(
                        'Played: ${_history.reversed.take(10).toList().reversed.join(' ')}',
                      ),
                    ],
                  ),
                if (_error != null) Text(_error!, textAlign: TextAlign.center),
                const SizedBox(height: 12),
                if (_started)
                  OutlinedButton(
                    onPressed: _acting ? null : _stop,
                    child: const Text('Stop'),
                  )
                else ...[
                  Row(
                    mainAxisAlignment: MainAxisAlignment.spaceEvenly,
                    children: [
                      ChoiceChip(
                        label: const Text('White'),
                        selected: !_black,
                        onSelected: (_) => setState(() {
                          _black = false;
                          _game = null;
                        }),
                      ),
                      ChoiceChip(
                        label: const Text('Black'),
                        selected: _black,
                        onSelected: (_) => setState(() {
                          _black = true;
                          _game = null;
                        }),
                      ),
                      DropdownButton<int>(
                        value: _clock,
                        onChanged: (index) => setState(() {
                          _clock = index ?? _clock;
                          _game = null;
                        }),
                        items: const [
                          DropdownMenuItem(value: 0, child: Text('1+0')),
                          DropdownMenuItem(value: 1, child: Text('1+1')),
                          DropdownMenuItem(value: 2, child: Text('2+1')),
                        ],
                      ),
                    ],
                  ),
                  FilledButton(
                    onPressed: _acting ? null : _startGame,
                    child: Text('Start Bullet ${time.$1 ~/ 60}+${time.$2}'),
                  ),
                ],
              ],
            ),
          ),
        ),
      ),
    );
  }

  String _milliseconds(Object? microseconds) =>
      ((microseconds as num? ?? 0) / 1000).toStringAsFixed(2);
}

/// Android can render U+265F as an emoji, ignoring the color of both sides.
class _PawnMark extends CustomPainter {
  const _PawnMark({required this.white});
  final bool white;

  @override
  void paint(Canvas canvas, Size size) {
    canvas.save();
    canvas.scale(size.width / 100, size.height / 100);
    final fill = Paint()..color = white ? const Color(0xfffaf4e8) : const Color(0xff191322);
    final outline = Paint()
      ..color = white ? const Color(0xff605774) : const Color(0xff5a506b)
      ..style = PaintingStyle.stroke
      ..strokeWidth = 2.3
      ..strokeJoin = StrokeJoin.round;
    final silhouette = Path()
      ..addOval(const Rect.fromLTWH(35, 10, 30, 30))
      ..moveTo(39, 40)
      ..lineTo(61, 40)
      ..quadraticBezierTo(59, 57, 75, 73)
      ..lineTo(75, 81)
      ..lineTo(25, 81)
      ..lineTo(25, 73)
      ..quadraticBezierTo(41, 57, 39, 40)
      ..close()
      ..addRRect(RRect.fromRectAndRadius(const Rect.fromLTWH(18, 81, 64, 10), const Radius.circular(3)));
    canvas.drawPath(silhouette, fill);
    canvas.drawPath(silhouette, outline);
    canvas.restore();
  }

  @override
  bool shouldRepaint(covariant _PawnMark oldDelegate) => white != oldDelegate.white;
}
