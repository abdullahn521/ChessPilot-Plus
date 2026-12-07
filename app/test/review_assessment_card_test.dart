import 'package:chesspilot/review_assessment_card.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  testWidgets('review shows the grade and hides long lines until requested', (
    tester,
  ) async {
    await tester.pumpWidget(
      const MaterialApp(
        home: Scaffold(
          body: ReviewAssessmentCard(
            assessment: {
              'label': 'Blunder',
              'source': 'Stockfish',
              'depth': 12,
              'description': 'Allows a tactical reply.',
              'best_line': ['e2e4', 'e7e5'],
              'played_line': ['d2d4', 'd7d5'],
            },
          ),
        ),
      ),
    );
    expect(find.text('Blunder'), findsOneWidget);
    expect(find.text('Stockfish · depth 12'), findsOneWidget);
    expect(find.text('Allows a tactical reply.'), findsOneWidget);
    expect(find.text('Best line'), findsNothing);
    await tester.tap(find.text('Analysis details'));
    await tester.pumpAndSettle();
    expect(find.text('Best line'), findsOneWidget);
    expect(find.text('Played line'), findsOneWidget);
    expect(find.text('e2e4 e7e5'), findsOneWidget);
  });

  testWidgets('incomplete evidence never displays a confident grade', (
    tester,
  ) async {
    await tester.pumpWidget(
      const MaterialApp(
        home: Scaffold(
          body: ReviewAssessmentCard(
            assessment: {
              'label': 'Blunder',
              'best_line': ['e2e4'],
            },
          ),
        ),
      ),
    );
    expect(find.text('No complete assessment available.'), findsOneWidget);
    expect(find.text('Blunder'), findsNothing);
    expect(find.text('Analysis details'), findsNothing);
  });

  testWidgets('review handles narrow width and large text without overflow', (
    tester,
  ) async {
    await tester.pumpWidget(
      const MaterialApp(
        home: Scaffold(
          body: Center(
            child: SizedBox(
              width: 280,
              child: MediaQuery(
                data: MediaQueryData(textScaler: TextScaler.linear(1.5)),
                child: SingleChildScrollView(
                  child: ReviewAssessmentCard(
                    assessment: {
                      'label': 'Excellent',
                      'source': 'Stockfish',
                      'depth': 12,
                      'description': 'A verified explanation of the move.',
                      'best_line': [],
                    },
                  ),
                ),
              ),
            ),
          ),
        ),
      ),
    );
    expect(tester.takeException(), isNull);
    expect(find.text('Excellent'), findsOneWidget);
    expect(find.text('Analysis details'), findsNothing);
  });
}
