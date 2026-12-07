import 'package:flutter/material.dart';

/// Presentation only: displays a completed-game/review assessment supplied
/// by the existing native reviewer. Never searches, submits moves or accesses
/// the capture pipeline.
class ReviewAssessmentCard extends StatelessWidget {
  const ReviewAssessmentCard({super.key, required this.assessment});

  final Map<dynamic, dynamic> assessment;

  static String? _text(Object? value) {
    if (value is! String || value.trim().isEmpty) return null;
    return value.trim();
  }

  static String? _line(Object? value) {
    if (value is! List || value.isEmpty) return null;
    if (value.any((entry) => entry is! String || entry.trim().isEmpty)) {
      return null;
    }
    return value.join(' ');
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final rawLabel = _text(assessment['label']);
    final label = switch (rawLabel?.toLowerCase()) {
      'best' => 'Best',
      'excellent' => 'Excellent',
      'good' => 'Good',
      'inaccuracy' => 'Inaccuracy',
      'mistake' => 'Mistake',
      'blunder' => 'Blunder',
      'calculatedsacrifice' || 'calculated sacrifice' => 'Calculated sacrifice',
      _ => null,
    };
    final source = _text(assessment['source']);
    final depth = assessment['depth'];
    final description = _text(assessment['description']);
    final best = _line(assessment['best_line']);
    final played = _line(assessment['played_line']);
    final hasEvidence =
        label != null &&
        source != null &&
        (source == 'Stockfish' ||
            source == 'Stockfish, prior side-to-move perspective') &&
        depth is int &&
        depth >= 12 &&
        description != null;
    final caution = const {
      'blunder',
      'mistake',
      'inaccuracy',
    }.contains(label?.toLowerCase());
    final accent = caution ? const Color(0xffffb66d) : const Color(0xffa8caff);

    return Card(
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Icon(
                  Icons.fact_check_outlined,
                  color: theme.colorScheme.primary,
                ),
                const SizedBox(width: 10),
                Expanded(
                  child: Text(
                    'Move review',
                    style: theme.textTheme.titleMedium,
                  ),
                ),
              ],
            ),
            const SizedBox(height: 12),
            if (!hasEvidence)
              const Text('No complete assessment available.')
            else ...[
              Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Icon(
                    caution ? Icons.warning_amber : Icons.info_outline,
                    color: accent,
                  ),
                  const SizedBox(width: 8),
                  Expanded(
                    child: Text(
                      label,
                      style: theme.textTheme.headlineSmall?.copyWith(
                        color: accent,
                        fontWeight: FontWeight.w600,
                      ),
                    ),
                  ),
                ],
              ),
              const SizedBox(height: 6),
              Text('$source · depth $depth', style: theme.textTheme.bodySmall),
              const SizedBox(height: 10),
              SelectableText(description),
              if (best != null || played != null) ...[
                const SizedBox(height: 8),
                ExpansionTile(
                  tilePadding: EdgeInsets.zero,
                  childrenPadding: EdgeInsets.zero,
                  title: const Text('Analysis details'),
                  children: [
                    if (best != null)
                      _ReviewLine(title: 'Best line', line: best),
                    if (played != null)
                      _ReviewLine(title: 'Played line', line: played),
                  ],
                ),
              ],
            ],
          ],
        ),
      ),
    );
  }
}

class _ReviewLine extends StatelessWidget {
  const _ReviewLine({required this.title, required this.line});

  final String title;
  final String line;

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.only(bottom: 12),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text(title, style: Theme.of(context).textTheme.labelLarge),
          const SizedBox(height: 4),
          SelectableText(line),
        ],
      ),
    );
  }
}
