import 'dart:async';
import 'dart:isolate';
import 'dart:io';
import 'package:flutter/foundation.dart';
import 'android_platform.dart';
import 'native_client.dart';

/// The snapshot is presentation data; Rust owns all settings and session state.
class PilotController extends ChangeNotifier {
  final AndroidPlatform? android;
  PilotController({AndroidPlatform? android})
    : android = android ?? (Platform.isAndroid ? AndroidPlatform() : null);
  bool get hasHumanGmPreview => _resources['human_gm_preview'] == true;
  bool get prefersHumanGm => _resources['human_gm_preferred'] == true;
  void showHumanGmPreference(bool selected) {
    if (_resources['human_gm_preferred'] == selected) return;
    _resources['human_gm_preferred'] = selected;
    if (!_disposed) notifyListeners();
  }
  bool get isAndroid => android != null;
  Map<String, dynamic>? platformState;
  Map<String, dynamic> _resources = {};
  bool _connecting = false;
  bool _refreshingPlatform = false;
  bool _statusPending = false;
  bool _captureAttempted = false;
  NativeClient? _client;
  int? _session;
  Timer? _timer;
  Map<String, dynamic>? state;
  String? error;
  bool setupAttempted = false;
  bool _disposed = false;
  Future<void>? _closing;

  void initialize({bool initializeEngine = true, NativeClient? client}) {
    if (_disposed || _session != null || _connecting || _closing != null) {
      return;
    }
    if (android != null) {
      unawaited(_initializeAndroid(initializeEngine, client));
      return;
    }
    try {
      _client = client ?? NativeClient.discover();
      final result = _client!.request({'command': 'open'});
      _session = result['session'] as int;
      state = result['state'] as Map<String, dynamic>;
      if (initializeEngine) command('initialize');
    } catch (e) {
      error = '$e';
    }
    notifyListeners();
  }

  Future<void> _initializeAndroid(
    bool initializeEngine,
    NativeClient? client,
  ) async {
    _connecting = true;
    try {
      final connected = await android!.connect();
      if (_disposed) return;
      _client = client;
      _session = connected['session'] as int;
      state = connected['state'] as Map<String, dynamic>;
      _resources = connected['resources'] as Map<String, dynamic>;
      platformState = connected['platform'] as Map<String, dynamic>;
      if (initializeEngine &&
          state!['engine_ready'] != true &&
          state!['busy'] != true) {
        command('initialize_engine');
      }
      _timer ??= Timer.periodic(const Duration(milliseconds: 500), (_) {
        command('status');
        unawaited(refreshPlatform());
      });
    } catch (e) {
      if (!_disposed) error = '$e';
    } finally {
      _connecting = false;
      if (!_disposed) notifyListeners();
    }
  }

  Future<void> refreshPlatform() async {
    if (_disposed || android == null || _refreshingPlatform) return;
    _refreshingPlatform = true;
    try {
      final next = await android!.status();
      if (_disposed) return;
      platformState = next;
      if (next['capture'] != true) _captureAttempted = false;
      if (next['capture'] == true &&
          next['touch'] == true &&
          !_captureAttempted &&
          state?['capture_ready'] != true &&
          state?['busy'] != true) {
        _captureAttempted = true;
        command('initialize_capture');
      }
    } catch (e) {
      if (!_disposed) error = '$e';
    } finally {
      _refreshingPlatform = false;
      if (!_disposed) notifyListeners();
    }
  }

  Future<void> platformAction(String name, [Object? arguments]) async {
    try {
      if (name == 'exit') {
        _timer?.cancel();
        _timer = null;
        _session = null;
      }
      await android!.action(name, arguments);
      if (name != 'exit' && !_disposed) {
        await refreshPlatform();
      }
    } catch (e) {
      if (!_disposed) {
        error = '$e';
        notifyListeners();
      }
    }
  }

  void retryCapture() {
    if (platformState?['capture'] != true ||
        platformState?['touch'] != true ||
        state?['busy'] == true ||
        state?['capture_ready'] == true) {
      return;
    }
    _captureAttempted = true;
    command('initialize_capture');
  }

  void configure(Map<String, dynamic> values) => command('configure', values);
  Future<Map<String, dynamic>> diagnostics() async {
    final path = _client?.path ?? NativeClient.discover().path;
    return Isolate.run(
      () => NativeClient(
        path,
      ).request({'command': 'diagnostics', 'include_tail': true}),
    );
  }

  Future<void> openLogs() async {
    if (android != null) {
      await android!.action('shareLogs');
      return;
    }
    final path = _client?.path ?? NativeClient.discover().path;
    await Isolate.run(
      () => NativeClient(path).request({'command': 'open_log_folder'}),
    );
  }

  Future<Map<String, dynamic>?> humanGm(
    String name, [
    Map<String, dynamic> values = const {},
  ]) async {
    final session = _session;
    final platform = android;
    if (session == null ||
        platform == null ||
        _disposed ||
        !hasHumanGmPreview ||
        !name.startsWith('human_gm_')) {
      return null;
    }
    final result = await platform.request({
      ...values,
      'command': name,
      'session': session,
    });
    return _session == session && !_disposed ? result : null;
  }

  Future<Map<String, dynamic>?> read(
    String name, [
    Map<String, dynamic> values = const {},
  ]) async {
    if (_disposed || _session == null || _closing != null) return null;
    try {
      final session = _session;
      final request = {...values, 'command': name, 'session': session};
      final platform = android;
      final result = platform == null
          ? _client!.request(request)
          : await platform.request(request);
      return _session == session && !_disposed ? result : null;
    } catch (e) {
      error = '$e';
      return null;
    }
  }

  void command(String name, [Map<String, dynamic> values = const {}]) {
    if (_disposed || _session == null || _closing != null) return;
    if (name == 'initialize' || name == 'initialize_engine') {
      setupAttempted = true;
    }
    if (android != null) {
      unawaited(_androidCommand(name, values));
      return;
    }
    try {
      final result = _client!.request({
        if (name.startsWith('initialize')) ..._resources,
        ...values,
        'command': name,
        'session': _session,
      });
      state = result['state'] as Map<String, dynamic>;
      error = state!['error'] as String?;
      if (state!['busy'] == true && _timer == null) {
        _timer = Timer.periodic(Duration(milliseconds: isAndroid ? 500 : 100), (
          _,
        ) {
          command('status');
          if (isAndroid) unawaited(refreshPlatform());
        });
      } else if (state!['busy'] != true && android == null) {
        _timer?.cancel();
        _timer = null;
      }
    } catch (e) {
      error = '$e';
      if (!isAndroid) {
        _timer?.cancel();
        _timer = null;
      }
    }
    notifyListeners();
  }

  Future<void> _androidCommand(String name, Map<String, dynamic> values) async {
    final session = _session;
    final polling = name == 'status';
    if (polling && _statusPending) return;
    if (polling) _statusPending = true;
    try {
      final result = await android!.request({
        if (name.startsWith('initialize')) ..._resources,
        ...values,
        'command': name,
        'session': session,
      });
      if (_disposed || _session != session) return;
      if (result == null) {
        _timer?.cancel();
        _timer = null;
        _session = null;
        return;
      }
      final next = result['state'] as Map<String, dynamic>;
      final previous = state?['generation'] as int? ?? 0;
      final previousSerial = state?['snapshot_serial'] as int? ?? 0;
      final nextSerial = next['snapshot_serial'] as int?;
      if ((next['generation'] as int? ?? 0) >= previous &&
          (nextSerial == null || nextSerial > previousSerial)) {
        state = next;
        error = next['error'] as String?;
      }
    } catch (e) {
      if (!_disposed && _session == session) error = '$e';
    } finally {
      if (polling) _statusPending = false;
      if (!_disposed) notifyListeners();
    }
  }

  Future<void> close() => _closing ??= _closeNative();

  Future<void> _closeNative() async {
    _timer?.cancel();
    _timer = null;
    final session = _session;
    final path = _client?.path;
    // The Android service owns the session while the Activity is backgrounded/recreated.
    if (android != null) {
      _session = null;
      return;
    }
    try {
      if (session != null && path != null) {
        await Isolate.run(() {
          NativeClient(path).request({'command': 'close', 'session': session});
        });
      }
      _session = null;
    } catch (_) {
      _closing = null;
      rethrow;
    }
  }

  @override
  void dispose() {
    _disposed = true;
    unawaited(
      close().catchError((Object error, StackTrace stack) {
        FlutterError.reportError(
          FlutterErrorDetails(
            exception: error,
            stack: stack,
            context: ErrorDescription('closing the native session'),
          ),
        );
      }),
    );
    super.dispose();
  }
}
