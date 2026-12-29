import 'package:flutter/material.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  runApp(const DashboardApp());
}

class DashboardApp extends StatelessWidget {
  const DashboardApp({super.key});

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'Lock-In',
      theme: LockinTheme.light(),
      darkTheme: LockinTheme.dark(),
      home: const DashboardHome(),
    );
  }
}

/// Read-only web surface. Buddy flows (approvals, pairing, unlock) live in the Lock-In app.
class DashboardHome extends StatelessWidget {
  const DashboardHome({super.key});

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(title: const Text('Dashboard')),
      body: const Center(child: Text('Sign in to see your Lock-In summary')),
    );
  }
}
