package dev.lockin.canvas;

import android.app.Activity;
import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Color;
import android.os.Bundle;
import android.view.View;
import android.view.WindowManager;
import android.widget.ImageView;

/**
 * Draws the image the harness names and nothing the accessibility tree can read.
 * A black frame is the FLAG_SECURE stand-in. The default fill is not black.
 */
public final class MainActivity extends Activity {
    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        show(getIntent());
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        show(intent);
    }

    private void show(Intent intent) {
        boolean secure = intent.getBooleanExtra("secure", false);
        if (secure) {
            getWindow().addFlags(WindowManager.LayoutParams.FLAG_SECURE);
        } else {
            getWindow().clearFlags(WindowManager.LayoutParams.FLAG_SECURE);
        }
        ImageView view = new ImageView(this);
        view.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
        view.setImageBitmap(picture(intent, secure));
        setContentView(view);
    }

    private Bitmap picture(Intent intent, boolean secure) {
        if (!secure) {
            String path = intent.getStringExtra("image");
            if (path != null && !path.isEmpty()) {
                Bitmap decoded = BitmapFactory.decodeFile(path);
                if (decoded != null) {
                    return decoded;
                }
            }
        }
        Bitmap bitmap = Bitmap.createBitmap(64, 48, Bitmap.Config.ARGB_8888);
        if (secure) {
            bitmap.eraseColor(Color.BLACK);
            return bitmap;
        }
        bitmap.eraseColor(Color.rgb(30, 90, 160));
        int stamp = intent.getIntExtra("stamp", 1);
        bitmap.setPixel(0, 0, Color.rgb(stamp & 0xff, 40, 20));
        return bitmap;
    }
}
