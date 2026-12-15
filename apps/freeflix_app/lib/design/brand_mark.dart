import 'package:material_ui/material_ui.dart';

import 'tokens.dart';

/// App mark inspired by the existing terminal logo, without the "CLI" wordmark.
class BrandMark extends StatelessWidget {
  const BrandMark({super.key, this.size = 40});

  final double size;

  @override
  Widget build(BuildContext context) {
    return SizedBox(
      width: size,
      height: size,
      child: CustomPaint(painter: _BrandMarkPainter()),
    );
  }
}

class _BrandMarkPainter extends CustomPainter {
  @override
  void paint(Canvas canvas, Size size) {
    final bounds = Offset.zero & size;
    final gradient = AppGradients.brand.createShader(bounds);

    final frame = RRect.fromRectAndRadius(
      Rect.fromLTWH(
        size.width * 0.08,
        size.height * 0.16,
        size.width * 0.84,
        size.height * 0.68,
      ),
      Radius.circular(size.width * 0.18),
    );
    canvas.drawRRect(
      frame,
      Paint()
        ..shader = gradient
        ..style = PaintingStyle.stroke
        ..strokeWidth = size.width * 0.065,
    );

    final play = Path()
      ..moveTo(size.width * 0.55, size.height * 0.37)
      ..lineTo(size.width * 0.77, size.height * 0.50)
      ..lineTo(size.width * 0.55, size.height * 0.63)
      ..close();
    canvas.drawPath(
      play,
      Paint()
        ..shader = gradient
        ..style = PaintingStyle.fill,
    );

    final chevron = Path()
      ..moveTo(size.width * 0.27, size.height * 0.38)
      ..lineTo(size.width * 0.40, size.height * 0.50)
      ..lineTo(size.width * 0.27, size.height * 0.62);
    canvas.drawPath(
      chevron,
      Paint()
        ..color = Colors.white
        ..style = PaintingStyle.stroke
        ..strokeCap = StrokeCap.round
        ..strokeJoin = StrokeJoin.round
        ..strokeWidth = size.width * 0.06,
    );
  }

  @override
  bool shouldRepaint(covariant CustomPainter oldDelegate) => false;
}
