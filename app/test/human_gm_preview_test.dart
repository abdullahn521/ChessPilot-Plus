import 'dart:async';
import 'dart:convert';

import 'package:chesspilot/android_platform.dart';
import 'package:chesspilot/main.dart';
import 'package:chesspilot/native_client.dart';
import 'package:chesspilot/pilot_controller.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  testWidgets('preview requires disclosure and shows scoped Coach response', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(600, 1400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final messenger =
        TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
    final native = NativeClient.discover();
    final opened = native.request({'command': 'open'});
    final session = opened['session'];
    final state = Map<String, dynamic>.from(opened['state'] as Map)
      ..['engine_ready'] = true;
    addTearDown(() => native.request({'command': 'close', 'session': session}));
    final requests = <Map<String, dynamic>>[];
    var active = false;
    Completer<String>? pendingAnswer;
    messenger.setMockMethodCallHandler(AndroidPlatform.channel, (call) async {
      if (call.method == 'connect') {
        return jsonEncode({
          'session': session,
          'state': state,
          'resources': {'human_gm_preview': true},
          'platform': <String, dynamic>{},
        });
      }
      if (call.method == 'status') return <String, dynamic>{};
      if (call.method != 'sessionRequest') return null;
      final args = jsonDecode(call.arguments as String) as Map<String, dynamic>;
      requests.add(args);
      if (args['command'] == 'human_gm_start') active = true;
      if (args['command'] == 'human_gm_stop') active = false;
      if (args['command'] == 'human_gm_ask') {
        if (pendingAnswer case final reply?) return reply.future;
        return jsonEncode({
          'answer': 'White is to move.',
          'source': 'Confirmed position and legal chess rules',
          'game': args['game'],
          'revision': args['revision'],
        });
      }
      if ((args['command'] as String).startsWith('human_gm_')) {
        return jsonEncode({
          'available': true,
          'game': active ? 2 : 0,
          'revision': 0,
          if (active) 'turn': 'white',
          'history': <String>[],
          'review': true,
        });
      }
      return jsonEncode({'session': session, 'state': state});
    });
    addTearDown(
      () => messenger.setMockMethodCallHandler(AndroidPlatform.channel, null),
    );
    final pilot = PilotController(android: AndroidPlatform())
      ..initialize(initializeEngine: false);
    await tester.pumpWidget(ChessPilotApp(controller: pilot));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Engine'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Human GM'));
    await tester.pumpAndSettle();
    final review = find.widgetWithText(
      OutlinedButton,
      'Review a position without Maia',
    );
    expect(tester.widget<OutlinedButton>(review).onPressed, isNull);
    await tester.tap(find.byType(CheckboxListTile));
    await tester.pumpAndSettle();
    await tester.tap(review);
    await tester.pumpAndSettle();
    expect(
      requests.lastWhere((r) => r['command'] == 'human_gm_start')['disclosed'],
      true,
    );
    await tester.tap(find.text('Coach conversation'));
    await tester.pumpAndSettle();
    await tester.enterText(
      find.widgetWithText(TextField, 'Ask Coach'),
      'Whose turn?',
    );
    await tester.tap(find.widgetWithText(OutlinedButton, 'Ask Coach'));
    await tester.pumpAndSettle();
    expect(find.text('White is to move.'), findsOneWidget);
    expect(
      find.text('Confirmed position and legal chess rules'),
      findsOneWidget,
    );
    final ask = requests.lastWhere((r) => r['command'] == 'human_gm_ask');
    expect(ask['game'], 2);
    expect(ask['revision'], 0);
    pendingAnswer = Completer<String>();
    await tester.tap(find.widgetWithText(OutlinedButton, 'Ask Coach'));
    await tester.pumpAndSettle();
    expect(find.text('Checking this position…'), findsOneWidget);
    final stop = find.widgetWithText(TextButton, 'Stop Human GM');
    await tester.ensureVisible(stop);
    expect(tester.widget<TextButton>(stop).onPressed, isNotNull);
    await tester.tap(stop);
    await tester.pumpAndSettle();
    pendingAnswer.complete(
      jsonEncode({
        'answer': 'Stale answer must never appear.',
        'game': 2,
        'revision': 0,
      }),
    );
    await tester.pumpAndSettle();
    expect(find.text('White is to move.'), findsNothing);
    expect(find.text('Stale answer must never appear.'), findsNothing);
    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pump();
    pilot.dispose();
  });
}
