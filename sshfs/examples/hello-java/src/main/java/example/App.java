package example;

public class App {
    public static void main(String[] args) {
        System.out.println("hello from " + System.getProperty("os.name") + " " + System.getProperty("os.arch")
                + ", Java " + Runtime.version());
    }
}
