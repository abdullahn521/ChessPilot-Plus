part of 'main.dart';

class _PlyNovaMobile extends StatefulWidget {
  const _PlyNovaMobile({
    required this.controller,
    required this.header,
    required this.setup,
    required this.depth,
    required this.delay,
  });

  final PilotController controller;
  final Widget header;
  final Widget setup;
  final Widget depth;
  final Widget delay;

  @override
  State<_PlyNovaMobile> createState() => _PlyNovaMobileState();
}

class _PlyNovaMobileState extends State<_PlyNovaMobile> {
  int section = 0;
  List<Map<String, dynamic>> games = [];
  Map<String, dynamic>? review;
  int selectedMove = 0;

  PilotController get pilot => widget.controller;
  Map<String, dynamic> get state => pilot.state!;
  Map get search => state['search'] as Map? ?? {};
  Map get tablebase => state['tablebase'] as Map? ?? {};
  Map get intelligence => state['intelligence'] as Map? ?? {};
  bool get busy => state['busy'] == true;

  static const _destinations = [
    NavigationDestination(
      icon: Icon(Icons.home_outlined),
      selectedIcon: Icon(Icons.home_rounded),
      label: 'Home',
    ),
    NavigationDestination(icon: Icon(Icons.memory_outlined), label: 'Engine'),
    NavigationDestination(icon: Icon(Icons.history_rounded), label: 'History'),
    NavigationDestination(icon: Icon(Icons.tune_rounded), label: 'Settings'),
  ];

  void _go(int next) {
    setState(() => section = next);
    if (next == 2) _readHistory();
  }

  Future<void> _readHistory() async {
    final result = await pilot.read('history');
    if (!mounted || result == null) return;
    final data = result['games'] as List?;
    setState(
      () => games = data?.whereType<Map<String, dynamic>>().toList() ?? [],
    );
  }

  @override
  Widget build(BuildContext context) => Scaffold(
    appBar: AppBar(
      title: section == 0 ? widget.header : Text(_destinations[section].label),
      titleSpacing: 14,
      scrolledUnderElevation: 0,
    ),
    body: SafeArea(
      top: false,
      child: Center(
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 630),
          child: ListView(
            key: PageStorageKey(section),
            padding: const EdgeInsets.fromLTRB(16, 10, 16, 24),
            children: switch (section) {
              1 => _engine(),
              2 => _history(),
              3 => _settings(),
              _ => _home(),
            },
          ),
        ),
      ),
    ),
    bottomNavigationBar: NavigationBar(
      selectedIndex: section,
      onDestinationSelected: _go,
      height: 66,
      backgroundColor: const Color(0xff191824),
      indicatorColor: const Color(0xff3c305c),
      labelBehavior: NavigationDestinationLabelBehavior.alwaysShow,
      destinations: _destinations,
    ),
  );

  List<Widget> _home() {
    final profile = search['profile'] as String? ?? 'blitz';
    final capture = state['capture_ready'] == true;
    final side = switch (state['color']) {
      'w' => 'White',
      'b' => 'Black',
      _ => 'Unconfirmed',
    };
    return [
      Container(
        decoration: BoxDecoration(
          color: const Color(0xff222031),
          borderRadius: BorderRadius.circular(20),
          border: Border.all(color: const Color(0xff4b3f65)),
        ),
        padding: const EdgeInsets.all(18),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(
              children: [
                const SizedBox.square(
                  dimension: 43,
                  child: CustomPaint(painter: _NovaMark()),
                ),
                const SizedBox(width: 12),
                Expanded(
                  child: Text(
                    'PlyNova Intelligence',
                    style: Theme.of(context).textTheme.titleLarge?.copyWith(
                      fontWeight: FontWeight.w700,
                    ),
                  ),
                ),
              ],
            ),
            const SizedBox(height: 12),
            Wrap(
              spacing: 8,
              runSpacing: 7,
              children: [
                _statusTag(
                  state['engine_ready'] == true
                      ? 'Engine ready'
                      : 'Engine starting',
                  Icons.memory_outlined,
                ),
                _statusTag(
                  capture ? 'Capture ready' : 'Screen sharing off',
                  Icons.screenshot_monitor_outlined,
                ),
                if (capture)
                  _statusTag(switch (state['recognition_stage']) {
                    'confirmed' => '$side · board confirmed',
                    'confirmation_required' => 'Board detected · review',
                    'position_conflict' => 'Position changed · reset',
                    'restart_confirmation_required' => 'Possible new game',
                    'scanning' => 'Checking board frames',
                    'retry_exhausted' || 'paused' => 'Board scans paused',
                    _ => 'Board unconfirmed',
                  }, Icons.grid_3x3),
              ],
            ),
            const SizedBox(height: 9),
            Text(
              intelligence['enabled'] == true
                  ? 'Local engine and cloud analysis available'
                  : 'Local analysis available offline',
              style: const TextStyle(color: Color(0xffc9c2d8)),
            ),
          ],
        ),
      ),
      const SizedBox(height: 14),
      _panel(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            const Text(
              'Search profile',
              style: TextStyle(fontWeight: FontWeight.w700),
            ),
            const SizedBox(height: 8),
            Wrap(
              spacing: 7,
              runSpacing: 4,
              children: [
                for (final entry in const {
                  'bullet': 'Bullet',
                  'blitz': 'Blitz',
                  'rapid': 'Rapid',
                }.entries)
                  ChoiceChip(
                    label: Text(entry.value),
                    selected: profile == entry.key,
                    onSelected: busy
                        ? null
                        : (_) => pilot.configure({'profile': entry.key}),
                  ),
              ],
            ),
            Text(switch (search['search_mode']) {
              'depth' => 'Fixed depth · Advanced selection',
              'time' => 'Fixed time · Advanced selection',
              'custom' => 'Custom adaptive search',
              _ => 'Adaptive search',
            }, style: const TextStyle(color: Color(0xffbeb8ce))),
          ],
        ),
      ),
      const SizedBox(height: 13),
      if (capture) ...[
        const SizedBox(height: 11),
        FilledButton.icon(
          onPressed: () => pilot.platformAction('showControls'),
          icon: const Icon(Icons.open_in_new),
          label: const Text('Show floating controls'),
        ),
        if (state['recognition_action'] == 'confirm_context')
          FilledButton.tonalIcon(
            onPressed: busy ? null : _confirmPosition,
            icon: const Icon(Icons.grid_3x3),
            label: const Text('Review detected position'),
          ),
        if ((state['missed_scans'] as int? ?? 0) >= 6)
          TextButton(
            onPressed: busy ? null : () => pilot.platformAction('scanBoard'),
            child: const Text('Board scans paused. Show the board and rescan'),
          ),
      ],
      widget.setup,
      if (pilot.error != null && state['engine_ready'] != true)
        TextButton.icon(
          onPressed: busy ? null : () => pilot.command('initialize_engine'),
          icon: const Icon(Icons.refresh),
          label: const Text('Retry engine setup'),
        ),
      const SizedBox(height: 13),
      if (state['new_game_hint'] == true) ...[
        TextButton.icon(
          onPressed: busy ? null : () => pilot.platformAction('confirmRestart'),
          icon: const Icon(Icons.refresh),
          label: const Text('Show board and confirm new game'),
        ),
        TextButton(
          onPressed: () => pilot.command('dismiss_restart'),
          child: const Text('Dismiss new-game suggestion'),
        ),
      ],
    ];
  }

  List<Widget> _engine() {
    final analysis = state['analysis'] as Map? ?? {};
    final metrics = analysis['metrics'] as Map? ?? {};
    final timing = state['timing'] as Map? ?? {};
    final score = analysis['score'] as Map? ?? {};
    return [
      _panel(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(
              state['engine_name'] as String? ?? 'Stockfish',
              style: Theme.of(context).textTheme.titleLarge,
            ),
            if (state['engine_variant'] case final String variant)
              _statusTag(variant, Icons.bolt_outlined),
            if (state['engine_executable'] case final String executable)
              Text(executable, style: Theme.of(context).textTheme.bodySmall),
            if (state['engine_fallback'] case final String fallback)
              Text(fallback),
            const SizedBox(height: 12),
            const SizedBox(height: 9),
            Wrap(
              spacing: 15,
              runSpacing: 8,
              children: [
                if (state['startup_ms'] case final num value)
                  _metric('Startup', '${value.toInt()} ms'),
                if (metrics['elapsed_ms'] case final num value)
                  _metric('Search', '${value.toInt()} ms'),
                if (analysis['depth'] case final num value)
                  _metric('Depth', value.toString()),
                if (metrics['nps'] case final num value)
                  _metric('Nodes/s', value.toString()),
                if (metrics['nodes'] case final num value)
                  _metric('Nodes', value.toString()),
                if (metrics['selective_depth'] case final num value)
                  _metric('Selective depth', value.toString()),
                if (metrics['requested_depth'] case final num value)
                  _metric('Requested depth', value.toString()),
                if (metrics['budget_ms'] case final num value)
                  _metric('Engine budget', '${value.toInt()} ms'),
                if (metrics['reason'] case final String value
                    when value.isNotEmpty)
                  _metric('Search ended', switch (value) {
                    'stable' => 'Stable evaluation',
                    'budget' => 'Time limit reached',
                    'cancelled' => 'Stopped',
                    _ => 'Complete',
                  }),
                if (score['value'] case final num value)
                  _metric(
                    'Evaluation',
                    score['kind'] == 'mate'
                        ? 'Mate $value'
                        : (value / 100).toStringAsFixed(2),
                  ),
                if (metrics['tablebase_hits'] case final num value)
                  _metric('Engine tablebase hits', value.toString()),
                if (state['ponder_hits'] case final num value)
                  _metric('Ponder hits', value.toString()),
                if (state['ponder_misses'] case final num value)
                  _metric('Ponder misses', value.toString()),
                if (timing['recognition_ms'] case final num value)
                  _metric('Recognition', '${value.toInt()} ms'),
                if (timing['validation_ms'] case final num value)
                  _metric('Validation', '${value.toInt()} ms'),
                if (timing['confirmed_ms'] case final num value)
                  _metric('Confirmed response', '${value.toInt()} ms'),
                if (tablebase['enabled'] == true) ...[
                  if (tablebase['latency_ms'] case final num value)
                    _metric('Last cloud request', '${value.toInt()} ms'),
                  if (tablebase['cache_hits'] case final num value)
                    _metric('Cache hits', value.toString()),
                  if (tablebase['cache_misses'] case final num value)
                    _metric('Cache misses', value.toString()),
                  if (tablebase['errors'] case final num value)
                    _metric('Cloud failures', value.toString()),
                  _metric('Endgame', switch (tablebase['status']) {
                    'cached' => 'Cached result',
                    'pending' => 'Checking Lichess',
                    'verified' => 'Verified tablebase result',
                    'unavailable' => 'Cloud unavailable',
                    _ => 'Local engine',
                  }),
                ],
              ],
            ),
            if (metrics['pv'] case final List moves when moves.isNotEmpty)
              Padding(
                padding: const EdgeInsets.only(top: 10),
                child: SelectableText(
                  'Principal variation  ${moves.join(' ')}',
                ),
              ),
            if (tablebase['result'] case final Map result)
              Padding(
                padding: const EdgeInsets.only(top: 12),
                child: Text(
                  'Syzygy · ${result['category']} · ${result['uci']}${result['dtz'] == null ? '' : ' · DTZ ${result['dtz']}'}',
                ),
              ),
            const SizedBox(height: 12),
            OutlinedButton.icon(
              onPressed: busy || state['engine_ready'] != true
                  ? null
                  : () => pilot.command('benchmark_engine'),
              icon: const Icon(Icons.speed_outlined),
              label: const Text('Run device benchmark'),
            ),
            TextButton.icon(
              onPressed: busy || state['engine_ready'] != true
                  ? null
                  : () => pilot.command('benchmark_engine', {
                      'compare_threads': true,
                    }),
              icon: const Icon(Icons.compare_arrows),
              label: const Text('Compare thread counts'),
            ),
            if (state['benchmark'] case final List samples)
              for (final sample in samples.whereType<Map>())
                Padding(
                  padding: const EdgeInsets.only(top: 6),
                  child: Text(
                    sample['status'] == 'deadline'
                        ? '${sample['position']} · ${sample['threads']} threads · missed ${sample['budget_ms']} ms deadline'
                        : '${sample['position']} · ${sample['threads']} threads · ${sample['elapsed_ms']} ms · depth ${sample['depth']}',
                  ),
                ),
          ],
        ),
      ),
      const SizedBox(height: 12),
      _panel(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(
              'Analysis sources',
              style: Theme.of(context).textTheme.titleMedium,
            ),
            ListTile(
              contentPadding: EdgeInsets.zero,
              leading: const Icon(Icons.analytics_outlined),
              title: const Text('Analyse a position'),
              subtitle: const Text('Paste a FEN for local analysis'),
              onTap: busy || state['engine_ready'] != true ? null : _analyzeFen,
            ),
            _providerState('Lichess Cloud', intelligence['lichess_cloud']),
            _providerState('Chess Cloud Database', intelligence['chessdb']),
            if (intelligence['results'] case final List results)
              for (final result in results.whereType<Map>())
                Padding(
                  padding: const EdgeInsets.only(bottom: 7),
                  child: Text(
                    '${switch (result['source']) {
                      'lichess_cloud' => 'Lichess Cloud',
                      'chessdb' => 'Chess Cloud Database',
                      _ => 'Local engine',
                    }}'
                    '${result['cached'] == true ? ' · Cached' : ''} · depth ${result['depth']}\n'
                    '${(result['pv'] as List? ?? const []).join(' ')}',
                  ),
                ),
          ],
        ),
      ),
      const SizedBox(height: 12),
      _panel(
        child: ExpansionTile(
          key: const PageStorageKey('android-advanced-engine'),
          tilePadding: EdgeInsets.zero,
          title: const Text('Advanced'),
          children: [
            _enum(
              'Search mode',
              search['search_mode'] as String? ?? 'adaptive',
              const {
                'adaptive': 'Adaptive',
                'depth': 'Fixed depth',
                'time': 'Fixed time',
                'custom': 'Custom adaptive',
              },
              (value) => pilot.configure({
                'search_mode': value,
                'time_ms': search['maximum_ms'] ?? 1000,
                'minimum_ms': search['minimum_ms'] ?? 150,
                'maximum_ms': search['maximum_ms'] ?? 1000,
              }),
            ),
            widget.depth,
            if (search['search_mode'] == 'time')
              _number(
                'Time limit (ms)',
                search['time_ms'] as int? ?? 1000,
                50,
                15000,
                (value) =>
                    pilot.configure({'search_mode': 'time', 'time_ms': value}),
              ),
            if (search['search_mode'] == 'custom') ...[
              _number(
                'Minimum time (ms)',
                search['minimum_ms'] as int? ?? 150,
                50,
                search['maximum_ms'] as int? ?? 1000,
                (value) => pilot.configure({
                  'search_mode': 'custom',
                  'minimum_ms': value,
                  'maximum_ms': search['maximum_ms'],
                }),
              ),
              _number(
                'Maximum time (ms)',
                search['maximum_ms'] as int? ?? 1000,
                search['minimum_ms'] as int? ?? 150,
                15000,
                (value) => pilot.configure({
                  'search_mode': 'custom',
                  'minimum_ms': search['minimum_ms'],
                  'maximum_ms': value,
                }),
              ),
            ],
            _number(
              'Engine threads',
              search['threads'] as int? ?? 2,
              1,
              8,
              (value) => pilot.configure({'threads': value}),
            ),
            _number(
              'Hash (MB)',
              search['hash_mb'] as int? ?? 128,
              64,
              512,
              (value) => pilot.configure({'hash_mb': value}),
            ),
            _number(
              'Analysis lines (MultiPV)',
              search['analysis_lines'] as int? ?? 1,
              1,
              3,
              (value) => pilot.configure({'analysis_lines': value}),
            ),
            SwitchListTile(
              contentPadding: EdgeInsets.zero,
              title: const Text('Pondering'),
              subtitle: const Text('Experimental · Auto play'),
              value: search['ponder'] == true,
              onChanged: busy
                  ? null
                  : (value) => pilot.configure({'ponder': value}),
            ),
          ],
        ),
      ),
    ];
  }

  Widget _number(
    String label,
    int value,
    int min,
    int max,
    ValueChanged<int> changed,
  ) => ListTile(
    contentPadding: EdgeInsets.zero,
    title: Text(label),
    trailing: Text('$value'),
    onTap: busy
        ? null
        : () async {
            String input = '$value';
            final next = await showDialog<int>(
              context: context,
              builder: (context) => AlertDialog(
                title: Text(label),
                content: TextFormField(
                  initialValue: '$value',
                  autofocus: true,
                  decoration: InputDecoration(helperText: '$min–$max'),
                  keyboardType: TextInputType.number,
                  onChanged: (next) => input = next,
                ),
                actions: [
                  TextButton(
                    onPressed: () => Navigator.pop(context),
                    child: const Text('Cancel'),
                  ),
                  FilledButton(
                    onPressed: () {
                      final parsed = int.tryParse(input);
                      if (parsed != null && parsed >= min && parsed <= max) {
                        Navigator.pop(context, parsed);
                      }
                    },
                    child: const Text('Apply'),
                  ),
                ],
              ),
            );
            if (next != null && mounted) changed(next);
          },
  );

  Widget _enum(
    String label,
    String value,
    Map<String, String> entries,
    ValueChanged<String> changed,
  ) => ListTile(
    contentPadding: EdgeInsets.zero,
    title: Text(label),
    trailing: DropdownButton<String>(
      value: entries.containsKey(value) ? value : entries.keys.first,
      items: [
        for (final item in entries.entries)
          DropdownMenuItem(value: item.key, child: Text(item.value)),
      ],
      onChanged: busy
          ? null
          : (next) {
              if (next != null) changed(next);
            },
    ),
  );

  List<Widget> _history() {
    final game = review;
    if (game == null) {
      return [
        if (games.isEmpty) const _EmptyHistory(),
        for (final item in games)
          Padding(
            padding: const EdgeInsets.only(bottom: 8),
            child: _panel(
              child: ListTile(
                contentPadding: EdgeInsets.zero,
                title: Text(
                  item['complete'] == true ? 'Completed game' : 'Partial game',
                ),
                subtitle: Text(
                  '${_gameDate(item)} · ${item['length']} plies · ${item['profile']} · ${item['result']}',
                ),
                trailing: const Icon(Icons.chevron_right),
                onTap: () async {
                  final result = await pilot.read('game', {'id': item['id']});
                  if (!mounted || section != 2 || result == null) return;
                  setState(() {
                    review = result;
                    selectedMove = 0;
                  });
                },
              ),
            ),
          ),
      ];
    }
    final moves = (game['plies'] as List? ?? []).whereType<Map>().toList();
    final active = moves.isEmpty ? null : moves[selectedMove];
    final searchTimes = moves.map((move) => move['search_ms']).whereType<num>();
    return [
      Row(
        children: [
          IconButton(
            tooltip: 'Return to history',
            onPressed: () => setState(() => review = null),
            icon: const Icon(Icons.arrow_back),
          ),
          Expanded(
            child: Text(
              game['complete'] == true ? 'Game review' : 'Partial game review',
            ),
          ),
          IconButton(
            tooltip: 'Share PGN file',
            onPressed: () => pilot.platformAction('shareGame', game['id']),
            icon: const Icon(Icons.ios_share),
          ),
          IconButton(
            tooltip: 'Delete game',
            onPressed: () => _deleteHistory(game['id']),
            icon: const Icon(Icons.delete_outline),
          ),
        ],
      ),
      _panel(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            const Text(
              'Evaluation for White',
              style: TextStyle(fontWeight: FontWeight.w700),
            ),
            Text(
              '${_gameDate(game)} · ${game['side'] == 'w'
                  ? 'White'
                  : game['side'] == 'b'
                  ? 'Black'
                  : 'Side unconfirmed'} · ${game['result']}',
            ),
            if (game['engine'] case final String engine)
              Text('$engine · ${game['profile']}'),
            if (moves.any((move) => move['evaluation_cp'] is num))
              SizedBox(
                height: 90,
                child: CustomPaint(
                  painter: _EvaluationLine(
                    moves,
                    sign:
                        game['evaluation_perspective'] != 'white' &&
                            game['side'] == 'b'
                        ? -1
                        : 1,
                  ),
                ),
              )
            else
              const Padding(
                padding: EdgeInsets.only(top: 8),
                child: Text('No recorded evaluations'),
              ),
            if (searchTimes.isNotEmpty)
              Text(
                '${(searchTimes.reduce((a, b) => a + b) / searchTimes.length).round()} ms average search · ${searchTimes.length} searches',
              ),
            if (game['ponder_hits'] case final num hits)
              Text('Pondering · $hits hits, ${game['ponder_misses']} misses'),
            if (game['cloud_results'] case final num lookups)
              Text('Cloud tablebase · $lookups advisory results'),
          ],
        ),
      ),
      if (active != null)
        TextButton.icon(
          onPressed: busy
              ? null
              : () {
                  pilot.command('review_position', {
                    'id': game['id'],
                    'ply': selectedMove,
                  });
                  _go(1);
                },
          icon: const Icon(Icons.search),
          label: Text('Analyse after ${active['san']}'),
        ),
      for (var i = 0; i < moves.length; i++)
        ListTile(
          selected: selectedMove == i,
          dense: true,
          title: Text('${i + 1}. ${moves[i]['san']}'),
          trailing: Text(
            moves[i]['search_ms'] == null ? '' : '${moves[i]['search_ms']} ms',
          ),
          onTap: () => setState(() => selectedMove = i),
        ),
    ];
  }

  String _gameDate(Map game) {
    final started = game['started'];
    if (started is! int) return 'Date unavailable';
    return MaterialLocalizations.of(
      context,
    ).formatCompactDate(DateTime.fromMillisecondsSinceEpoch(started * 1000));
  }

  Future<void> _deleteHistory([Object? id]) async {
    final accepted = await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        title: Text(id == null ? 'Delete saved games?' : 'Delete this game?'),
        content: const Text('Export any games you want to keep first.'),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(context, false),
            child: const Text('Cancel'),
          ),
          FilledButton(
            onPressed: () => Navigator.pop(context, true),
            child: const Text('Delete'),
          ),
        ],
      ),
    );
    if (mounted && accepted == true) {
      if (id == null) {
        await pilot.read('clear_history');
      } else {
        await pilot.read('delete_game', {'id': id});
      }
      if (!mounted) return;
      setState(() => review = null);
      await _readHistory();
    }
  }

  Future<void> _confirmPosition() async {
    final placement = state['recognition_preview'] as String?;
    final generation = state['generation'];
    if (placement == null) return;
    final squares = <String>[
      for (final rank in placement.split('/'))
        for (final symbol in rank.split(''))
          if (int.tryParse(symbol) case final int count)
            ...List.filled(count, '')
          else
            symbol,
    ];
    if (squares.length != 64) return;
    final player = state['color'] == 'w' ? 'White' : 'Black';
    const glyphs = {
      'K': '♔',
      'Q': '♕',
      'R': '♖',
      'B': '♗',
      'N': '♘',
      'P': '♙',
      'k': '♚',
      'q': '♛',
      'r': '♜',
      'b': '♝',
      'n': '♞',
      'p': '♟',
    };
    const names = {
      'k': 'king',
      'q': 'queen',
      'r': 'rook',
      'b': 'bishop',
      'n': 'knight',
      'p': 'pawn',
    };
    var matches = false;
    String? viewingSide;
    final bottom = await showDialog<String>(
      context: context,
      builder: (context) => StatefulBuilder(
        builder: (context, update) => AlertDialog(
          title: const Text('Review detected position'),
          scrollable: true,
          content: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              const Text(
                'Compare every piece with your practice board. If a square differs, return to the board and scan again.',
              ),
              const SizedBox(height: 12),
              AspectRatio(
                aspectRatio: 1,
                child: Column(
                  children: [
                    for (var row = 0; row < 8; row++)
                      Expanded(
                        child: Row(
                          children: [
                            for (var col = 0; col < 8; col++)
                              Expanded(
                                child: _piecePreview(
                                  squares[row * 8 + col],
                                  glyphs,
                                  names,
                                  row,
                                  col,
                                ),
                              ),
                          ],
                        ),
                      ),
                  ],
                ),
              ),
              CheckboxListTile(
                contentPadding: EdgeInsets.zero,
                controlAffinity: ListTileControlAffinity.leading,
                value: matches,
                title: Text('Every square matches and $player is to move'),
                onChanged: (value) => update(() => matches = value == true),
              ),
              DropdownButton<String>(
                isExpanded: true,
                hint: const Text('Side at the bottom'),
                value: viewingSide,
                items: const [
                  DropdownMenuItem(value: 'w', child: Text('White at bottom')),
                  DropdownMenuItem(value: 'b', child: Text('Black at bottom')),
                ],
                onChanged: (value) => update(() => viewingSide = value),
              ),
              const Text(
                'Castling and en passant are unavailable when earlier moves are unknown.',
              ),
            ],
          ),
          actions: [
            TextButton(
              onPressed: () => Navigator.pop(context),
              child: const Text('Cancel'),
            ),
            FilledButton(
              onPressed: matches && viewingSide != null
                  ? () => Navigator.pop(context, viewingSide)
                  : null,
              child: const Text('Confirm position'),
            ),
          ],
        ),
      ),
    );
    if (mounted &&
        bottom != null &&
        state['recognition_preview'] == placement &&
        state['generation'] == generation) {
      await pilot.platformAction('confirmTurn', {
        'bottom': bottom,
        'reviewed_placement': placement,
      });
    }
  }

  Widget _piecePreview(
    String piece,
    Map<String, String> glyphs,
    Map<String, String> names,
    int row,
    int col,
  ) {
    final name = names[piece.toLowerCase()];
    final label = name == null
        ? 'empty'
        : '${piece == piece.toLowerCase() ? 'Black' : 'White'} $name';
    return Semantics(
      label: 'Row ${row + 1}, column ${col + 1}: $label',
      excludeSemantics: true,
      child: ColoredBox(
        color: (row + col).isEven
            ? const Color(0xffd8cceb)
            : const Color(0xff8373a5),
        child: Center(
          child: FittedBox(
            child: Text(
              glyphs[piece] ?? '',
              style: const TextStyle(fontSize: 26, color: Color(0xff17131d)),
            ),
          ),
        ),
      ),
    );
  }

  List<Widget> _settings() => [
    if (state['storage_status'] == 'restore_failed' ||
        state['storage_status'] == 'save_failed')
      ListTile(
        leading: const Icon(Icons.warning_amber_outlined),
        title: Text(
          state['storage_status'] == 'restore_failed'
              ? 'Saved data could not be opened'
              : 'Local changes could not be saved',
        ),
        subtitle: Text(
          state['storage_status'] == 'restore_failed'
              ? 'Existing files are preserved. Changes apply for this session.'
              : 'Check available device storage before relying on new saves.',
        ),
      ),
    _panel(
      child: Column(
        children: [
          SwitchListTile(
            contentPadding: EdgeInsets.zero,
            title: const Text('Automatic board recognition'),
            value: state['auto_recognition'] != false,
            onChanged: (value) => pilot.configure({'auto_recognition': value}),
          ),
          SwitchListTile(
            contentPadding: EdgeInsets.zero,
            title: const Text('My pieces are normally at the bottom'),
            subtitle: const Text(
              'Uses the detected orientation when it can be verified.',
            ),
            value: state['bottom_convention'] == true,
            onChanged: busy
                ? null
                : (value) => pilot.configure({'bottom_convention': value}),
          ),
          _enum(
            'Player side',
            state['color'] as String? ?? 'auto',
            const {'auto': 'Unconfirmed', 'w': 'White', 'b': 'Black'},
            (value) => pilot.command('new_game', {
              'color': value == 'auto' ? null : value,
            }),
          ),
          ListTile(
            contentPadding: EdgeInsets.zero,
            title: const Text('Review detected position'),
            subtitle: const Text(
              'Confirm an observed practice position and its orientation.',
            ),
            onTap: busy || state['recognition_action'] != 'confirm_context'
                ? null
                : _confirmPosition,
          ),
          if (pilot.platformState?['capture'] == true &&
              state['capture_ready'] != true)
            ListTile(
              contentPadding: EdgeInsets.zero,
              title: const Text('Retry loading board detector'),
              onTap: busy ? null : pilot.retryCapture,
            ),
          ListTile(
            contentPadding: EdgeInsets.zero,
            title: const Text('Show board and scan'),
            onTap: busy || state['capture_ready'] != true
                ? null
                : () => pilot.platformAction('scanBoard'),
          ),
          ListTile(
            contentPadding: EdgeInsets.zero,
            title: const Text('Show board and calibrate'),
            subtitle: Text(
              state['calibrated'] == true
                  ? 'A board region is saved on this device.'
                  : 'Open the board behind PlyNova before calibrating.',
            ),
            onTap: busy || state['capture_ready'] != true
                ? null
                : () => pilot.platformAction('calibrateBoard'),
          ),
          ListTile(
            contentPadding: EdgeInsets.zero,
            title: const Text('Clear calibration'),
            onTap: busy || state['calibrated'] != true
                ? null
                : () => pilot.command('clear_calibration'),
          ),
          ListTile(
            contentPadding: EdgeInsets.zero,
            title: const Text('New game'),
            onTap: busy ? null : () => pilot.command('new_game'),
          ),
          _enum(
            'Touch gesture',
            state['mode'] as String? ?? 'drag',
            const {'drag': 'Drag', 'click': 'Tap'},
            (value) => pilot.configure({'mode': value}),
          ),
          SwitchListTile(
            contentPadding: EdgeInsets.zero,
            title: const Text('Kingside castling'),
            value: state['kingside'] == true,
            onChanged: busy ? null : (v) => pilot.configure({'kingside': v}),
          ),
          SwitchListTile(
            contentPadding: EdgeInsets.zero,
            title: const Text('Queenside castling'),
            value: state['queenside'] == true,
            onChanged: busy ? null : (v) => pilot.configure({'queenside': v}),
          ),
          widget.delay,
        ],
      ),
    ),
    const SizedBox(height: 12),
    _panel(
      child: Column(
        children: [
          SwitchListTile(
            contentPadding: EdgeInsets.zero,
            title: const Text('Overlay animations'),
            value: state['overlay_animations'] != false,
            onChanged: (value) =>
                pilot.configure({'overlay_animations': value}),
          ),
          SwitchListTile(
            contentPadding: EdgeInsets.zero,
            title: const Text('Opaque overlay glass'),
            value: state['overlay_contrast'] == true,
            onChanged: (value) => pilot.configure({'overlay_contrast': value}),
          ),
          ListTile(
            contentPadding: EdgeInsets.zero,
            title: const Text('Reset floating control position'),
            onTap: () => pilot.platformAction('resetOverlayPosition'),
          ),
        ],
      ),
    ),
    const SizedBox(height: 12),
    _panel(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            'Cloud & storage',
            style: Theme.of(context).textTheme.titleMedium,
          ),
          SwitchListTile(
            contentPadding: EdgeInsets.zero,
            title: const Text('Cloud intelligence'),
            subtitle: const Text(
              'Lichess evaluation, Syzygy and Chess Cloud Database. Local analysis remains available offline.',
            ),
            value: intelligence['enabled'] == true,
            onChanged: _cloudConsent,
          ),
          if (intelligence['enabled'] != true && tablebase['enabled'] == true)
            SwitchListTile(
              contentPadding: EdgeInsets.zero,
              title: const Text('Lichess Syzygy consent'),
              value: true,
              onChanged: (_) => pilot.configure({'cloud_tablebase': false}),
            ),
          ListTile(
            contentPadding: EdgeInsets.zero,
            title: const Text('Clear analysis cache'),
            subtitle: Text(
              '${intelligence['cache_entries'] ?? 0} saved analyses',
            ),
            onTap: () => pilot.command('clear_analysis_cache'),
          ),
          ListTile(
            contentPadding: EdgeInsets.zero,
            title: const Text('Diagnostics / logs'),
            onTap: () => showDialog<void>(
              context: context,
              builder: (_) => DiagnosticsDialog(controller: pilot),
            ),
          ),
          ListTile(
            contentPadding: EdgeInsets.zero,
            title: const Text('About PlyNova'),
            onTap: () => showAboutDialog(
              context: context,
              applicationName: 'PlyNova',
              applicationVersion: '2.0.4',
              children: const [
                Text(
                  'Based on ChessPilot. Engine by the Stockfish contributors. Optional analysis from Lichess and Chess Cloud Database.',
                ),
              ],
            ),
          ),
          ListTile(
            contentPadding: EdgeInsets.zero,
            title: const Text('Delete saved games'),
            onTap: _deleteHistory,
          ),
        ],
      ),
    ),
  ];

  Widget _statusTag(String label, IconData icon) => DecoratedBox(
    decoration: BoxDecoration(
      color: const Color(0xff302944),
      borderRadius: BorderRadius.circular(20),
    ),
    child: Padding(
      padding: const EdgeInsets.symmetric(vertical: 6, horizontal: 8),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          Icon(icon, size: 14, color: const Color(0xffcbb4ff)),
          const SizedBox(width: 5),
          Flexible(child: Text(label, style: const TextStyle(fontSize: 12))),
        ],
      ),
    ),
  );

  Widget _providerState(String label, Object? status) => ListTile(
    dense: true,
    contentPadding: EdgeInsets.zero,
    title: Text(label),
    trailing: Text(switch (status) {
      'available' => 'Available',
      'cached' => 'Cached',
      'requesting' => 'Checking',
      'rate_limited' => 'Rate limited',
      'unavailable' => 'Unavailable',
      _ => intelligence['enabled'] == true ? 'On for analysis' : 'Off',
    }),
  );

  Future<void> _cloudConsent(bool enabled) async {
    if (!enabled) {
      pilot.configure({'cloud_analysis': false, 'cloud_tablebase': false});
      return;
    }
    final allowed = await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        title: const Text('Enable cloud intelligence?'),
        content: const Text(
          'PlyNova sends eligible chess positions to Lichess and Chess Cloud Database. Use it for analysis, local computers and games that explicitly allow assistance.',
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(context, false),
            child: const Text('Cancel'),
          ),
          FilledButton(
            onPressed: () => Navigator.pop(context, true),
            child: const Text('Enable'),
          ),
        ],
      ),
    );
    if (mounted && allowed == true) {
      pilot.configure({'cloud_analysis': true, 'cloud_tablebase': true});
    }
  }

  Future<void> _analyzeFen() async {
    String fen = '';
    final input = await showDialog<String>(
      context: context,
      builder: (context) => AlertDialog(
        title: const Text('Analyse a position'),
        content: TextField(
          autofocus: true,
          maxLines: 2,
          decoration: const InputDecoration(labelText: 'Position FEN'),
          onChanged: (text) => fen = text.trim(),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(context),
            child: const Text('Cancel'),
          ),
          FilledButton(
            onPressed: () => Navigator.pop(context, fen),
            child: const Text('Analyse'),
          ),
        ],
      ),
    );
    if (mounted && input != null && input.isNotEmpty) {
      pilot.command('analyze', {'fen': input});
    }
  }

  Widget _metric(String label, String value) => Column(
    crossAxisAlignment: CrossAxisAlignment.start,
    children: [
      Text(value, style: const TextStyle(fontWeight: FontWeight.w700)),
      Text(label),
    ],
  );

  Widget _panel({required Widget child}) => Card(
    child: Padding(
      padding: const EdgeInsets.fromLTRB(15, 13, 15, 13),
      child: child,
    ),
  );
}

class _EmptyHistory extends StatelessWidget {
  const _EmptyHistory();
  @override
  Widget build(BuildContext context) => const Padding(
    padding: EdgeInsets.all(22),
    child: Text(
      'Confirmed moves are saved here after the game ends or you reset it.',
    ),
  );
}

class _EvaluationLine extends CustomPainter {
  const _EvaluationLine(this.moves, {required this.sign});
  final List<Map> moves;
  final int sign;
  @override
  void paint(Canvas canvas, Size size) {
    final line = Paint()
      ..color = const Color(0xff9c87fc)
      ..strokeWidth = 2
      ..style = PaintingStyle.stroke;
    final path = Path();
    final marker = Paint()..color = line.color;
    var connected = false;
    for (var i = 0; i < moves.length; i++) {
      final value = moves[i]['evaluation_cp'] as num?;
      if (value == null) continue;
      final x = i / (moves.length < 2 ? 1 : moves.length - 1) * size.width;
      final y = (0.5 - (value * sign).clamp(-1000, 1000) / 2000) * size.height;
      if (connected) {
        path.lineTo(x, y);
      } else {
        path.moveTo(x, y);
      }
      canvas.drawCircle(Offset(x, y), 2.2, marker);
      connected = true;
    }
    canvas.drawLine(
      Offset(0, size.height / 2),
      Offset(size.width, size.height / 2),
      Paint()..color = const Color(0xff554c6b),
    );
    canvas.drawPath(path, line);
  }

  @override
  bool shouldRepaint(_EvaluationLine oldDelegate) =>
      oldDelegate.moves != moves || oldDelegate.sign != sign;
}

class _NovaMark extends CustomPainter {
  const _NovaMark();
  @override
  void paint(Canvas canvas, Size size) {
    canvas.scale(size.width / 48, size.height / 48);
    canvas.drawRRect(
      RRect.fromRectAndRadius(
        const Rect.fromLTWH(0, 0, 48, 48),
        const Radius.circular(12),
      ),
      Paint()..color = const Color(0xff27213b),
    );
    final knight = Path()
      ..moveTo(9, 34)
      ..lineTo(31, 34)
      ..lineTo(32, 29)
      ..lineTo(27, 17)
      ..lineTo(19, 10)
      ..lineTo(17, 18)
      ..lineTo(10, 24)
      ..lineTo(13, 28)
      ..lineTo(20, 25)
      ..lineTo(16, 31)
      ..close();
    canvas.drawPath(knight, Paint()..color = const Color(0xfff2edff));
    final nova = Path()
      ..moveTo(36, 6)
      ..lineTo(38, 12)
      ..lineTo(44, 14)
      ..lineTo(38, 16)
      ..lineTo(36, 22)
      ..lineTo(34, 16)
      ..lineTo(28, 14)
      ..lineTo(34, 12)
      ..close();
    canvas.drawPath(nova, Paint()..color = const Color(0xff9c87fc));
  }

  @override
  bool shouldRepaint(_NovaMark oldDelegate) => false;
}
