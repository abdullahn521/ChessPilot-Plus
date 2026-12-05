import 'dart:convert';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:chesspilot/android_platform.dart';
import 'package:chesspilot/main.dart';
import 'package:chesspilot/native_client.dart';
import 'package:chesspilot/pilot_controller.dart';

void main() {
  testWidgets(
    'phone setup adopts one native session across Activity recreation',
    (tester) async {
      final client = NativeClient.discover();
      final id = client.request({'command': 'open'})['session'];
      final calls = <String>[];
      final messenger =
          TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
      var simulatedCaptureReady = false;
      var platform = <String, dynamic>{
        'touch': false,
        'capture': false,
        'error': null,
      };
      messenger.setMockMethodCallHandler(AndroidPlatform.channel, (call) async {
        calls.add(call.method);
        if (call.method == 'connect') {
          return jsonEncode({
            'session': id,
            'state': client.request({
              'command': 'status',
              'session': id,
            })['state'],
            'resources': <String, dynamic>{},
            'platform': platform,
          });
        }
        if (call.method == 'status') return platform;
        if (call.method == 'sessionRequest') {
          final request =
              jsonDecode(call.arguments as String) as Map<String, dynamic>;
          if (request['session'] != id) return null;
          final reply = client.request(request);
          if (reply['state'] case final Map nativeState
              when simulatedCaptureReady) {
            nativeState.addAll(<String, dynamic>{
              'engine_ready': true,
              'capture_ready': true,
              'automation_ready': true,
            });
          }
          return jsonEncode(reply);
        }
        return null;
      });
      addTearDown(() {
        messenger.setMockMethodCallHandler(AndroidPlatform.channel, null);
        client.request({'command': 'close', 'session': id});
      });
      tester.view.physicalSize = const Size(360, 700);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.resetPhysicalSize);
      addTearDown(tester.view.resetDevicePixelRatio);
      final first = PilotController(android: AndroidPlatform())
        ..initialize(initializeEngine: false);
      await tester.pump();
      expect(first.error, isNull);
      first.configure({'depth': 22});
      await tester.pumpWidget(ChessPilotApp(controller: first));
      expect(find.byType(Slider), findsNothing);
      await tester.tap(find.text('Engine'));
      await tester.pumpAndSettle();
      await tester.drag(find.byType(ListView), const Offset(0, -340));
      await tester.pumpAndSettle();
      await tester.ensureVisible(find.text('Advanced'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Advanced'));
      await tester.pumpAndSettle();
      final depthSlider = tester.widget<Slider>(find.byType(Slider));
      await tester.tap(find.text('Home'));
      await tester.pumpAndSettle();
      expect(depthSlider.min, 8);
      expect(depthSlider.max, 30);
      expect(depthSlider.divisions, 22);
      await tester.scrollUntilVisible(find.text('Bullet'), 220);
      await tester.ensureVisible(find.text('Bullet'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Bullet'));
      await tester.pumpAndSettle();
      expect(first.state!['search']['search_mode'], 'adaptive');
      expect(first.state!['search']['profile'], 'bullet');
      await tester.tap(find.text('History'));
      await tester.pumpAndSettle();
      expect(
        find.textContaining('Confirmed moves are saved here'),
        findsOneWidget,
      );
      await tester.tap(find.text('Settings'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Automatic board recognition'));
      await tester.pumpAndSettle();
      expect(first.state!['auto_recognition'], false);
      await tester.scrollUntilVisible(find.text('Overlay animations'), 250);
      await tester.ensureVisible(find.text('Overlay animations'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Overlay animations'));
      await tester.pumpAndSettle();
      expect(first.state!['overlay_animations'], false);
      await tester.scrollUntilVisible(find.text('Cloud intelligence'), 250);
      await tester.ensureVisible(find.text('Cloud intelligence'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Cloud intelligence'));
      await tester.pumpAndSettle();
      expect(find.text('Enable cloud intelligence?'), findsOneWidget);
      expect(first.state!['tablebase']['enabled'], false);
      await tester.tap(find.text('Cancel'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Home'));
      await tester.pumpAndSettle();
      await tester.scrollUntilVisible(
        find.text('Open accessibility settings'),
        -220,
      );
      expect(find.text('Open accessibility settings'), findsOneWidget);
      expect(find.text('Share entire display'), findsNothing);
      expect(find.byTooltip('Shortcuts'), findsNothing);
      await tester.tap(find.byTooltip('Help and logs'));
      await tester.pumpAndSettle();
      expect(find.text('Keyboard shortcuts'), findsNothing);
      expect(find.textContaining('floating bubble'), findsOneWidget);
      expect(find.text('Diagnostics / logs'), findsOneWidget);
      await tester.tap(find.text('Close'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Open accessibility settings'));
      await tester.pumpAndSettle();
      expect(find.text('Touch control for chess moves'), findsOneWidget);
      expect(calls.where((name) => name == 'enableTouch'), isEmpty);
      await tester.tap(find.text('Cancel'));
      await tester.pumpAndSettle();
      expect(calls.where((name) => name == 'enableTouch'), isEmpty);
      await tester.ensureVisible(find.text("Can't enable touch control?"));
      await tester.pumpAndSettle();
      await tester.tap(find.text("Can't enable touch control?"));
      await tester.pumpAndSettle();
      expect(find.textContaining('Allow restricted settings'), findsOneWidget);
      expect(
        find.textContaining('App management (or See all apps)'),
        findsOneWidget,
      );
      await tester.ensureVisible(find.text('Open PlyNova App info'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Open PlyNova App info'));
      await tester.pump();
      expect(calls, contains('appInfo'));
      await tester.ensureVisible(find.text('Open accessibility settings'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Open accessibility settings'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Continue'));
      await tester.pump();
      platform = {
        'touch': true,
        'capture': false,
        'error': 'Accessibility service disconnected; restart capture',
      };
      await first.refreshPlatform();
      await tester.pump();
      expect(find.text('Setup needs attention'), findsNothing);
      expect(find.text('Touch control enabled'), findsOneWidget);
      expect(find.text('Share your board'), findsOneWidget);
      await tester.tap(find.text('Share entire display'));
      await tester.pump();
      expect(
        calls,
        containsAllInOrder(['connect', 'enableTouch', 'startCapture']),
      );
      simulatedCaptureReady = true;
      first.configure({'color': 'w'});
      await tester.pumpAndSettle();
      expect(find.text('Play Next Move'), findsNothing);
      expect(first.state!['capture_ready'], isTrue, reason: first.error);
      await tester.drag(find.byType(ListView), const Offset(0, 680));
      await tester.pumpAndSettle();
      await tester.ensureVisible(find.text('Show floating controls'));
      await tester.pump();
      await tester.tap(find.text('Show floating controls'));
      await tester.pump();
      expect(calls, contains('showControls'));
      await tester.tap(find.byTooltip('Stop sharing and exit'));
      await tester.pump();
      expect(calls, contains('exit'));
      final statusCalls = calls.where((name) => name == 'status').length;
      await tester.pump(const Duration(seconds: 1));
      expect(calls.where((name) => name == 'status').length, statusCalls);
      expect(tester.takeException(), isNull);
      await tester.pumpWidget(const SizedBox());
      await first.close();
      first.dispose();
      expect(
        (client.request({'command': 'status', 'session': id})['state']
            as Map)['depth'],
        22,
      );
      final second = PilotController(android: AndroidPlatform())
        ..initialize(initializeEngine: false);
      await tester.pump();
      expect(second.state!['depth'], 22);
      expect(second.state!['overlay_animations'], false);
      expect(second.state!['auto_recognition'], false);
      expect(second.error, isNull);
      expect(second.state!['color'], 'w');
      final updated = client.request({
        'command': 'new_game',
        'session': id,
        'color': 'b',
      });
      expect(updated['session'], id);
      await tester.pump(const Duration(milliseconds: 500));
      expect(second.state!['color'], 'b');
      expect(second.state!['depth'], 22);
      expect(second.state!['auto_mode'], false);
      second.dispose();
    },
  );

  testWidgets('a detected practice position requires review and orientation', (
    tester,
  ) async {
    const placement = 'rnbqkbnr/pppp1ppp/8/4p3/4P3/8/PPPP1PPP/RNBQKBNR';
    final messenger =
        TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
    final confirmations = <Object?>[];
    final platform = {'touch': true, 'capture': true, 'error': null};
    final snapshot = <String, dynamic>{
      'generation': 9,
      'depth': 15,
      'delay': 0.4,
      'mode': 'drag',
      'kingside': false,
      'queenside': false,
      'capture_ready': true,
      'engine_ready': true,
      'color': 'w',
      'recognition_action': 'confirm_context',
      'recognition_stage': 'confirmation_required',
      'recognition_preview': placement,
    };
    messenger.setMockMethodCallHandler(AndroidPlatform.channel, (call) async {
      if (call.method == 'confirmTurn') confirmations.add(call.arguments);
      return switch (call.method) {
        'connect' => jsonEncode({
          'session': 1,
          'state': snapshot,
          'resources': <String, dynamic>{},
          'platform': platform,
        }),
        'sessionRequest' => jsonEncode({'state': snapshot}),
        'status' => platform,
        _ => null,
      };
    });
    final pilot = PilotController(android: AndroidPlatform())
      ..initialize(initializeEngine: false);
    addTearDown(() {
      messenger.setMockMethodCallHandler(AndroidPlatform.channel, null);
    });

    tester.view.physicalSize = const Size(360, 800);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    await tester.pump();
    await tester.pumpWidget(ChessPilotApp(controller: pilot));
    await tester.scrollUntilVisible(find.text('Review detected position'), 180);
    await tester.ensureVisible(find.text('Review detected position'));
    await tester.tap(find.text('Review detected position'));
    await tester.pumpAndSettle();
    final submit = find.widgetWithText(FilledButton, 'Confirm position');
    expect(tester.widget<FilledButton>(submit).onPressed, isNull);
    expect(confirmations, isEmpty);
    expect(find.text('♚'), findsOneWidget);

    final verified = find.text('Every square matches and White is to move');
    await tester.ensureVisible(verified);
    await tester.tap(verified);
    expect(tester.widget<FilledButton>(submit).onPressed, isNull);
    final orientation = find.byType(DropdownButton<String>);
    await tester.ensureVisible(orientation);
    await tester.tap(orientation);
    await tester.pumpAndSettle();
    await tester.tap(find.text('White at bottom').last);
    await tester.pumpAndSettle();
    await tester.tap(submit);
    await tester.pumpAndSettle();
    expect(confirmations, [
      {'bottom': 'w', 'reviewed_placement': placement},
    ]);
    await tester.pumpWidget(const SizedBox());
    await pilot.close();
    pilot.dispose();
  });
}
