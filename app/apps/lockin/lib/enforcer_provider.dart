import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';

final enforcerProvider = Provider<Enforcer>((ref) => Enforcer());
