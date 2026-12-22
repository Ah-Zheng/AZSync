import 'dart:ffi';

Future<void> main() async {
  final library = DynamicLibrary.open('target/libjobs.dylib');
  final start = library.lookupFunction<Int32 Function(), int Function()>('start');
  final step = library.lookupFunction<Int32 Function(Int32), int Function(int)>('step');
  final events = [step(0), start(), start(), step(0)];
  await Future<void>.delayed(Duration.zero);
  events.addAll([step(1), step(0), start(), step(0), step(0), step(0), step(0)]);
  if (events.join(',') != '-1,0,-2,1,-3,-1,0,1,2,3,-1') {
    throw StateError('Unexpected events $events');
  }
  print(events);
}
