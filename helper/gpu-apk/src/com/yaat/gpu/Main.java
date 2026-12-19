package com.yaat.gpu;

import android.app.Activity;
import android.os.Bundle;
import android.widget.TextView;

/** Only explains what this app is, so nobody wonders why it is on the phone. */
public class Main extends Activity {
    @Override
    protected void onCreate(Bundle b) {
        super.onCreate(b);
        TextView tv = new TextView(this);
        tv.setPadding(48, 96, 48, 48);
        tv.setTextSize(15);
        tv.setText("YAAT GPU\n\n"
            + "Ứng dụng nhỏ đi kèm YAAT (Yet Another Android Toolkit) trên máy tính. "
            + "Nó chỉ đọc xung nhịp GPU để YAAT hiển thị trong tab Giám sát phần cứng.\n\n"
            + "Không xin quyền nào, không có quyền Internet, không lưu hay gửi dữ liệu đi đâu.\n\n"
            + "Gỡ cài đặt bất cứ lúc nào bằng nút trong YAAT hoặc như app thông thường.\n\n"
            + "A tiny companion of YAAT for the PC. It only reads the GPU clock so YAAT can show it. "
            + "No permissions, no Internet access, nothing is stored or sent anywhere. Uninstall it any time.");
        setContentView(tv);
    }
}
