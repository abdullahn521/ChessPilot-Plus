import 'package:chesspilot/bullet_practice.dart';
import 'package:chesspilot/pilot_controller.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

class _Fixture extends PilotController {
  bool started = false;
  bool stopped = false;
  Map<String, dynamic>? input;
  Map<String, dynamic> get game => {
    'id': 13,
    'human': 'w',
    'turn': input == null ? 'w' : 'b',
    'legal': input == null ? ['e2e4'] : <String>[],
    'white_ms': 60000,
    'black_ms': 60000,
    'history': input == null ? <String>[] : ['e2e4'],
    'placement': input == null
        ? 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR'
        : 'rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR',
    'result': stopped ? 'Stopped' : null,
  };

  @override
  Future<Map<String, dynamic>?> read(
    String name, [
    Map<String, dynamic> values = const {},
  ]) async {
    return switch (name) {
      'practice_start' => (started = true) ? {'id': 13} : null,
      'practice_stop' => (stopped = true) ? {} : null,
      'practice_status' => {'practice': game},
      'practice_play' => {'practice': _played(values)},
      _ => throw StateError('Unexpected command: $name'),
    };
  }

  Map<String, dynamic> _played(Map<String, dynamic> values) {
    input = values;
    return game;
  }
}

void main() {
  testWidgets(
    'Bullet Extreme commits a local move and stops without screen sharing',
    (tester) async {
      tester.view.physicalSize = const Size(420, 1000);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.resetPhysicalSize);
      addTearDown(tester.view.resetDevicePixelRatio);
      final pilot = _Fixture();
      addTearDown(pilot.dispose);
      await tester.pumpWidget(
        MaterialApp(home: BulletPracticeScreen(pilot: pilot)),
      );
      await tester.tap(find.text('Start Bullet 1+0'));
      await tester.pump();
      expect(pilot.started, true);
      expect(find.text('Your move'), findsOneWidget);
      await tester.tap(find.byKey(const ValueKey('bullet-square-e2')));
      await tester.pump();
      await tester.tap(find.byKey(const ValueKey('bullet-square-e4')));
      await tester.pump();
      expect(pilot.input, {'id': 13, 'ply': 0, 'uci': 'e2e4'});
      expect(find.text('Stockfish thinking'), findsOneWidget);
      await tester.tap(find.text('Stop'));
      await tester.pump();
      expect(pilot.stopped, true);
      expect(find.text('Stopped'), findsOneWidget);
      await tester.pumpWidget(const SizedBox.shrink());
    },
  );
}
