import 'dart:convert';
import 'package:flutter/services.dart';

class AndroidPlatform {
  static const channel = MethodChannel('chesspilot/android');
  Future<Map<String, dynamic>> connect() async =>
      jsonDecode((await channel.invokeMethod<String>('connect'))!)
          as Map<String, dynamic>;
  Future<Map<String, dynamic>> status() async => Map<String, dynamic>.from(
    (await channel.invokeMapMethod<String, dynamic>('status'))!,
  );
  Future<Map<String, dynamic>?> request(Map<String, dynamic> values) async {
    final response = await channel.invokeMethod<String>(
      'sessionRequest',
      jsonEncode(values),
    );
    return response == null
        ? null
        : jsonDecode(response) as Map<String, dynamic>;
  }

  Future<void> action(String name, [Object? arguments]) =>
      channel.invokeMethod<void>(name, arguments);
}
