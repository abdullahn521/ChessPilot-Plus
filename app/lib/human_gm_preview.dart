part of 'main.dart';

/// Separate ledger for explicit, disclosed practice and move-by-move review.
/// It does not capture a board, add a practice board or send touch events.
class _HumanGmPreview extends StatefulWidget {
  const _HumanGmPreview({required this.pilot});
  final PilotController pilot;

  @override
  State<_HumanGmPreview> createState() => _HumanGmPreviewState();
}

class _HumanGmPreviewState extends State<_HumanGmPreview> {
  final _fen = TextEditingController();
  final _history = TextEditingController();
  final _move = TextEditingController();
  final _clock = TextEditingController();
  final _question = TextEditingController();
  Map<String, dynamic> _state = {};
  String? _report;
  ({String text, String? source})? _coachAnswer;
  String? _coachError;
  Map? _coachDiagnostics;
  bool _askingCoach = false;
  int _coachRequest = 0;
  String? _error;
  String _side = 'white';
  bool _disclosed = false;
  bool _calling = false;
  bool _importing = false;
  bool _listening = false;
  bool _commentaryEnabled = true;
  bool _autoVoice = false;
  bool _conversationEnabled = true;
  bool _preferredMode = false;
  bool _localCoachBuild = false;
  String? _spokenMaiaKey;
  bool get _active => _state['turn'] is String;
  bool get _working =>
      _state['loading'] == true ||
      _state['busy'] == true ||
      _state['assessment_busy'] == true;

  @override
  void initState() {
    super.initState();
    _call('status');
    _preferences();
  }

  @override
  void dispose() {
    // Stop only the isolated Human GM session, not Standard Chess.
    _voice('close');
    widget.pilot
        .humanGm('human_gm_stop')
        .then<void>((_) {}, onError: (Object _) {});
    for (final controller in [_fen, _history, _move, _clock, _question]) {
      controller.dispose();
    }
    super.dispose();
  }

  Future<void> _preferences([Map<String, bool> next = const {}]) async {
    try {
      final response = await AndroidPlatform.channel.invokeMethod<String>(
        'humanGmPreferences',
        jsonEncode(next),
      );
      if (mounted && response != null) {
        final saved = jsonDecode(response) as Map;
        final wasSpeaking = _autoVoice;
        setState(() {
          _commentaryEnabled = saved['commentary'] == true;
          _autoVoice = saved['voice'] == true;
          _conversationEnabled = saved['conversation'] != false;
          if (!_conversationEnabled) _clearCoach();
          _preferredMode = saved['prefer_human_gm'] == true;
          _localCoachBuild = saved['local_coach_build'] == true;
        });
        widget.pilot.showHumanGmPreference(_preferredMode);
        if (wasSpeaking && !_autoVoice && _active) _voice('mute');
      }
    } catch (_) {
      // Stored presentation options are optional; never block the game or
      // start voice by default when the platform settings service is absent.
    }
  }

  Future<void> _call(
    String action, [
    Map<String, dynamic> extra = const {},
  ]) async {
    if (_calling) return;
    setState(() {
      _calling = true;
      _error = null;
      if (action == 'start' || action == 'confirm' || action == 'stop') {
        _clearCoach();
      }
    });
    final key = {'game': _state['game'], 'revision': _state['revision']};
    try {
      final response = await widget.pilot.humanGm('human_gm_$action', {
        ...key,
        ...extra,
      });
      if (!mounted || response == null) return;
      setState(() {
        if (response['available'] == true) {
          if (response['game'] != _state['game'] ||
              response['revision'] != _state['revision']) {
            _report = null;
            _clearCoach();
          }
          _state = response;
        } else if (response['result'] case final Map attempt) {
          _report = (attempt['explanation'] ?? attempt['hint']).toString();
        }
      });
      if (_autoVoice) {
        if (response['maia_explanation'] case {
          'status': 'confirmed',
          'text': final String text,
        }) {
          final key = '${response['game']}:${response['revision']}';
          if (_spokenMaiaKey != key) {
            _spokenMaiaKey = key;
            _voice('speak', text: text);
          }
        }
      }
    } catch (e) {
      if (mounted) {
        setState(() => _error = e is PlatformException ? e.message : '$e');
      }
    } finally {
      if (mounted) {
        setState(() => _calling = false);
        if (_working || _state['maia_explanation_pending'] == true) {
          Future<void>.delayed(const Duration(milliseconds: 250), () {
            if (mounted &&
                (_working || _state['maia_explanation_pending'] == true)) {
              _call('status');
            }
          });
        }
      }
    }
  }

  void _clearCoach() {
    _coachRequest++;
    _askingCoach = false;
    _coachAnswer = null;
    _coachError = null;
    _coachDiagnostics = null;
  }

  Future<void> _askCoach() async {
    final question = _question.text.trim();
    final game = _state['game'];
    final revision = _state['revision'];
    if (!_active ||
        _calling ||
        _askingCoach ||
        question.isEmpty ||
        game is! int ||
        revision is! int) {
      return;
    }
    final request = ++_coachRequest;
    bool current() =>
        mounted &&
        request == _coachRequest &&
        game == _state['game'] &&
        revision == _state['revision'];
    setState(() {
      _askingCoach = true;
      _coachAnswer = null;
      _coachError = null;
      _coachDiagnostics = null;
    });
    try {
      final response = await widget.pilot.humanGm('human_gm_ask', {
        'game': game,
        'revision': revision,
        'question': question,
      });
      if (!current() ||
          response == null ||
          response['game'] != game ||
          response['revision'] != revision) {
        return;
      }
      if (response['answer'] case final String text) {
        setState(() {
          _coachAnswer = (text: text, source: response['source'] as String?);
          _coachDiagnostics = response['coach_diagnostic'] as Map?;
        });
      }
    } catch (e) {
      if (current()) {
        setState(() => _coachError = e is PlatformException ? e.message : '$e');
      }
    } finally {
      if (current()) setState(() => _askingCoach = false);
    }
  }

  String? _coachTiming() {
    final diagnostic = _coachDiagnostics;
    if (diagnostic == null) return null;
    final status = switch (diagnostic['state']) {
      'gemma_selected' => 'Gemma selected verified facts',
      'timed_out' => 'Timed out; used verified fallback',
      'model_unavailable' => 'Model unavailable; used verified fallback',
      'rejected_output' => 'Model output rejected; used verified fallback',
      'inference_failed' => 'Inference failed; used verified fallback',
      'disabled' => 'Local model disabled',
      _ => 'Used verified chess facts only',
    };
    const labels = {
      'elapsed_ms': 'Total',
      'queue_ms': 'Queue',
      'worker_ms': 'Worker',
      'init_ms': 'Cold load',
      'decode_ms': 'Decode',
    };
    return [
      status,
      for (final entry in labels.entries)
        if (diagnostic[entry.key] case final int ms when ms >= 0)
          '${entry.value}: $ms ms',
    ].join(' · ');
  }

  Future<void> _voice(String action, {String? text}) async {
    if (action == 'listen') setState(() => _listening = true);
    try {
      final answer = await AndroidPlatform.channel.invokeMethod<String>(
        'humanGmVoice',
        jsonEncode({
          'action': action,
          'identity': '${_state['game']}:${_state['revision']}',
          'text': ?text,
        }),
      );
      if (action == 'listen' && mounted && answer != null) {
        _question.text = answer;
      }
    } catch (e) {
      if (mounted && action != 'close') {
        setState(() => _error = e is PlatformException ? e.message : '$e');
      }
    } finally {
      if (action == 'listen' && mounted) setState(() => _listening = false);
    }
  }

  Future<void> _import({bool gemma = false}) async {
    setState(() => _importing = true);
    try {
      final filename = await AndroidPlatform.channel.invokeMethod<String>(
        gemma ? 'humanGmImportGemma' : 'humanGmImport',
      );
      if (mounted && filename != null) {
        setState(() => _report = 'Verified and imported $filename.');
      }
    } catch (e) {
      if (mounted) {
        setState(() => _error = e is PlatformException ? e.message : '$e');
      }
    } finally {
      if (mounted) setState(() => _importing = false);
    }
  }

  void _start({bool review = false, String? challenge}) {
    _call('start', {
      'disclosed': _disclosed,
      'review': review,
      'side': _side,
      'challenge': ?challenge,
      if (challenge == null && _fen.text.trim().isNotEmpty)
        'fen': _fen.text.trim(),
      if (challenge == null && _history.text.trim().isNotEmpty)
        'history': _history.text.trim().split(RegExp(r'\s+')),
    });
  }

  @override
  Widget build(BuildContext context) {
    final suggestion = _state['suggested'] as Map?;
    final challenges = _state['challenges'] as List? ?? [];
    final challenge = _state['challenge'] as String?;
    final check = switch (_state['checks']) {
      2 => 'Double check',
      1 => 'Check',
      _ => 'Not in check',
    };
    final blocked = _calling || _working;
    return Scaffold(
      appBar: AppBar(title: const Text('Human GM')),
      body: ListView(
        padding: const EdgeInsets.all(16),
        children: [
          Text(
            _state['disclosure'] as String? ??
                'Disclosed Maia-3 engine. Only for supported practice and review.',
          ),
          const SizedBox(height: 8),
          if (!_active) ...[
            CheckboxListTile(
              title: const Text(
                'I understand this is engine-assisted practice',
              ),
              value: _disclosed,
              onChanged: (value) => setState(() => _disclosed = value ?? false),
            ),
            OutlinedButton(
              onPressed: _importing ? null : () => _import(),
              child: Text(
                _importing
                    ? 'Verifying model…'
                    : 'Import a privately obtained, compatible Maia model',
              ),
            ),
            DropdownButtonFormField<String>(
              initialValue: _side,
              decoration: const InputDecoration(labelText: 'Human GM side'),
              items: const [
                DropdownMenuItem(value: 'white', child: Text('White')),
                DropdownMenuItem(value: 'black', child: Text('Black')),
              ],
              onChanged: (value) => setState(() => _side = value ?? 'white'),
            ),
            TextField(
              controller: _fen,
              maxLines: 2,
              maxLength: 160,
              decoration: const InputDecoration(
                labelText: 'Starting FEN (optional)',
              ),
            ),
            TextField(
              controller: _history,
              maxLines: 2,
              decoration: const InputDecoration(
                labelText: 'Moves already played (UCI, e.g. e2e4 e7e5)',
              ),
            ),
            FilledButton(
              onPressed: !_disclosed || blocked || _importing
                  ? null
                  : () => _start(),
              child: const Text('Start disclosed sparring ledger'),
            ),
            OutlinedButton(
              onPressed: !_disclosed || blocked
                  ? null
                  : () => _start(review: true),
              child: const Text('Review a position without Maia'),
            ),
            const SizedBox(height: 12),
            Text(
              _state['challenge_disclosure'] as String? ?? 'Recovery Challenge',
            ),
            for (final entry in challenges.whereType<Map>())
              ListTile(
                contentPadding: EdgeInsets.zero,
                title: Text('${entry['title']}'),
                subtitle: Text('${entry['disadvantage']}'),
                onTap: !_disclosed || blocked
                    ? null
                    : () => _start(challenge: '${entry['id']}'),
              ),
          ] else ...[
            Text(
              _state['loading'] == true
                  ? 'Verifying and loading the Maia model…'
                  : 'Model: ${_state['model'] ?? 'Not loaded'}',
            ),
            Text(
              'Turn: ${_state['turn']} · $check · ${_state['board_status']}',
            ),
            if (_state['coach_activity'] case final String activity)
              Text(activity),
            ExpansionTile(
              title: const Text('PlyNova Intelligence'),
              subtitle: const Text('Why Maia moved, confirmed-position facts'),
              children: [
                if (_state['maia_explanation'] case final Map note) ...[
                  ListTile(
                    leading: const Icon(Icons.psychology_outlined),
                    title: const Text('Maia-3 decision'),
                    subtitle: Text(note['text'] as String? ?? ''),
                  ),
                  TextButton(
                    onPressed: () =>
                        _voice('speak', text: note['text'] as String?),
                    child: const Text('Read Maia’s explanation aloud'),
                  ),
                ] else if (_state['maia_explanation_pending'] == true)
                  const ListTile(
                    title: Text('Preparing the confirmed move explanation…'),
                  )
                else
                  const ListTile(
                    title: Text('No confirmed Maia move to explain yet.'),
                  ),
              ],
            ),
            if (_state['terminal'] == true) const Text('Match ended.'),
            if (_state['review'] == true && challenge == null) ...[
              OutlinedButton(
                onPressed: blocked || (_state['revision'] as int? ?? 0) == 0
                    ? null
                    : () => _call('assess'),
                child: Text(
                  _state['assessment_busy'] == true
                      ? 'Stockfish is checking the exact move…'
                      : 'Grade confirmed move with Stockfish',
                ),
              ),
              if (_state['assessment_status']
                  case final String assessmentStatus)
                Text(assessmentStatus),
              if (_state['assessment'] case final Map assessment) ...[
                ReviewAssessmentCard(assessment: assessment),
              ],
            ],
            if (challenge != null)
              SelectableText('Starting FEN: ${_state['starting_fen']}'),
            if (_state['history'] case final List history)
              SelectableText(
                'Confirmed moves: ${history.isEmpty ? 'None' : history.join(' ')}',
              ),
            if (suggestion != null) ...[
              Text(
                'Human GM suggests ${suggestion['uci']} (not yet confirmed)',
              ),
              Text(
                'Decision: ${(suggestion['decision_ms'] as num?)?.toStringAsFixed(1) ?? '—'} ms'
                '${suggestion['prepared'] == true ? ' · Prepared reply' : ''}',
              ),
              if (suggestion['wdl'] case final List values
                  when values.length == 3)
                Text(
                  'Maia win/draw/loss estimate for the side to move: '
                  '${values.map((v) => '${((v as num) * 100).toStringAsFixed(0)}%').join(' / ')}',
                ),
            ],
            if (challenge == null && _state['review'] != true) ...[
              Text(
                'Prepared: ${_state['prepared']} · Hits: ${_state['prediction_hits']} · Fresh: ${_state['prediction_misses']}',
              ),
              TextField(
                controller: _clock,
                keyboardType: TextInputType.number,
                decoration: const InputDecoration(
                  labelText: 'Actual clock left in milliseconds',
                ),
              ),
              FilledButton(
                onPressed:
                    blocked ||
                        _state['model'] == null ||
                        suggestion != null ||
                        _state['turn'] != _state['side'] ||
                        _state['terminal'] == true
                    ? null
                    : () => _call('suggest', {
                        'remaining_ms': int.tryParse(_clock.text),
                      }),
                child: const Text('Ask Maia for a move'),
              ),
            ],
            TextField(
              controller: _move,
              maxLength: 5,
              decoration: const InputDecoration(
                labelText: 'Move in UCI (such as e2e4)',
              ),
            ),
            OutlinedButton(
              onPressed:
                  blocked || (_state['terminal'] == true && challenge == null)
                  ? null
                  : () => _call(
                      challenge == null ? 'confirm' : 'challenge_attempt',
                      {'uci': _move.text.trim()},
                    ),
              child: Text(
                challenge == null
                    ? 'Confirm move actually played'
                    : 'Try this recovery move',
              ),
            ),
            const SizedBox(height: 8),
            SwitchListTile(
              title: const Text('Show confirmed move commentary'),
              value: _commentaryEnabled,
              onChanged: (value) => _preferences({'commentary': value}),
            ),
            SwitchListTile(
              title: const Text('Speak confirmed Maia commentary'),
              value: _autoVoice,
              onChanged: (value) => _preferences({'voice': value}),
            ),
            if (_commentaryEnabled)
              if (_state['commentary'] case final String comment) Text(comment),
            if (_conversationEnabled)
              ExpansionTile(
                title: const Text('Coach conversation'),
                subtitle: const Text('Optional questions and follow-ups'),
                children: [
                  TextField(
                    controller: _question,
                    maxLength: 320,
                    maxLines: 2,
                    decoration: const InputDecoration(labelText: 'Ask Coach'),
                  ),
                  OutlinedButton(
                    onPressed: _calling || _askingCoach ? null : _askCoach,
                    child: Text(
                      _askingCoach ? 'Checking this position…' : 'Ask Coach',
                    ),
                  ),
                  if (_coachAnswer case final answer?)
                    ListTile(
                      contentPadding: const EdgeInsets.symmetric(
                        horizontal: 12,
                      ),
                      title: SelectableText(answer.text),
                      subtitle: answer.source == null
                          ? null
                          : Text(answer.source!),
                    ),
                  if (_coachError case final String message)
                    Text(
                      message,
                      style: TextStyle(
                        color: Theme.of(context).colorScheme.error,
                      ),
                    ),
                  Wrap(
                    spacing: 8,
                    children: [
                      TextButton(
                        onPressed: _listening ? null : () => _voice('listen'),
                        child: Text(
                          _listening ? 'Listening…' : 'Dictate question',
                        ),
                      ),
                      TextButton(
                        onPressed: _coachAnswer == null
                            ? null
                            : () => _voice('speak', text: _coachAnswer!.text),
                        child: const Text('Read answer aloud'),
                      ),
                      TextButton(
                        onPressed: () => _voice('interrupt'),
                        child: const Text('Interrupt speech'),
                      ),
                      TextButton(
                        onPressed: () => _voice('mute'),
                        child: const Text('Mute'),
                      ),
                    ],
                  ),
                ],
              ),
            ExpansionTile(
              title: const Text('Advanced Coach settings'),
              children: [
                if (_localCoachBuild)
                  if (_coachTiming() case final String timing)
                    ListTile(
                      title: const Text('Last Coach request'),
                      subtitle: Text(timing),
                    ),
                if (_localCoachBuild)
                  TextButton(
                    onPressed: _importing ? null : () => _import(gemma: true),
                    child: const Text(
                      'Import privately obtained Gemma Coach model',
                    ),
                  ),

                SwitchListTile(
                  title: const Text('Enable Coach conversation'),
                  value: _conversationEnabled,
                  onChanged: (value) => _preferences({'conversation': value}),
                ),
                SwitchListTile(
                  title: const Text('Remember Human GM preference'),
                  subtitle: const Text(
                    'Does not resume an earlier game or change Standard Chess.',
                  ),
                  value: _preferredMode,
                  onChanged: (value) =>
                      _preferences({'prefer_human_gm': value}),
                ),
              ],
            ),
            TextButton(
              onPressed: _calling ? null : () => _call('stop'),
              child: const Text('Stop Human GM'),
            ),
          ],
          if (_report != null) SelectableText(_report!),
          if ((_error ?? _state['error']) case final String message)
            Text(
              message,
              style: TextStyle(color: Theme.of(context).colorScheme.error),
            ),
        ],
      ),
    );
  }
}
